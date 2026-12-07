"""Unit tests for scripts/har_tool.py.

All HAR data is synthetic (scripts/tests/synthetic.har.json and in-memory fixtures built
here); no test reads a real capture. Run from the repository root with:

    python -I -m unittest discover -s scripts/tests
"""

from __future__ import annotations

import argparse
import contextlib
import io
import json
import re
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

import har_tool  # noqa: E402  (path set up above)

SYNTHETIC_HAR = Path(__file__).resolve().parent / "synthetic.har.json"
SYNTHETIC_JWT = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJzeW50aGV0aWMifQ.dGVzdC1zaWc"


def run_tool(argv: list[str]) -> tuple[int, str, str]:
    """Runs har_tool.main with captured stdio; returns (exit code, stdout, stderr)."""
    stdout, stderr = io.StringIO(), io.StringIO()
    with contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(stderr):
        code = har_tool.main(argv)
    return code, stdout.getvalue(), stderr.getvalue()


class TempDirTestCase(unittest.TestCase):
    def setUp(self) -> None:
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.tmp = Path(temporary.name)

    def sanitize(self) -> tuple[dict, str]:
        out = self.tmp / "out.har"
        code, stdout, stderr = run_tool(["sanitize", str(SYNTHETIC_HAR), str(out)])
        self.assertEqual(code, 0, stderr)
        return json.loads(out.read_text(encoding="utf-8")), stdout

    def fixture(self, pattern: str = "schedule") -> tuple[dict, str]:
        out = self.tmp / "out.json"
        code, stdout, stderr = run_tool(
            ["fixture", str(SYNTHETIC_HAR), "--match", pattern, str(out)]
        )
        self.assertEqual(code, 0, stderr)
        return json.loads(out.read_text(encoding="utf-8")), stdout


def entries(har: dict) -> list[dict]:
    return har["log"]["entries"]


class HelperTests(unittest.TestCase):
    def test_secret_key_detection(self) -> None:
        self.assertTrue(har_tool.is_secret_key("csrfToken"))
        self.assertTrue(har_tool.is_secret_key("Set-Cookie"))
        self.assertTrue(har_tool.is_secret_key("state"))
        self.assertTrue(har_tool.is_secret_key("x-api-key"))
        self.assertTrue(har_tool.is_secret_key("authorizationCode"))
        self.assertFalse(har_tool.is_secret_key("roomCode"))
        self.assertFalse(har_tool.is_secret_key("content-type"))
        self.assertFalse(har_tool.is_secret_key("monkey"))
        self.assertFalse(har_tool.is_secret_key("week"))

    def test_secret_value_shapes(self) -> None:
        jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.doZjgNryP4J3jVmNHl0w5N_xgL0"
        self.assertTrue(har_tool.looks_secret_value(jwt))
        self.assertTrue(har_tool.looks_secret_value("a" * 40 + "B1"))
        self.assertTrue(har_tool.looks_secret_value("0123456789abcdef0123456789abcdef"))
        self.assertFalse(
            har_tool.looks_secret_value("3f8a2b1c-9d4e-4f6a-8b7c-2d5e6f7a8b9c")
        )
        self.assertFalse(har_tool.looks_secret_value("42"))
        self.assertFalse(har_tool.looks_secret_value("Matematik"))

    def test_template_path(self) -> None:
        self.assertEqual(
            har_tool.template_path(
                "/api/lessons/42/by/2026-12-07/3f8a2b1c-9d4e-4f6a-8b7c-2d5e6f7a8b9c"
            ),
            "/api/lessons/{id}/by/{date}/{uuid}",
        )

    def test_shift_date_string(self) -> None:
        self.assertEqual(har_tool.shift_date_string("2026-12-07"), "2026-11-16")
        self.assertEqual(
            har_tool.shift_date_string("2026-12-07T08:00:00Z"), "2026-11-16T08:00:00Z"
        )
        self.assertEqual(har_tool.shift_date_string("07/12/2026"), "16/11/2026")
        self.assertEqual(har_tool.shift_date_string("not a date"), "not a date")

    def test_shift_date_string_keeps_out_of_range_sentinels(self) -> None:
        # .NET min-value sentinels would underflow the shift; they carry no personal data.
        self.assertEqual(har_tool.shift_date_string("0001-01-01"), "0001-01-01")
        self.assertEqual(
            har_tool.shift_date_string("0001-01-01T00:00:00"), "0001-01-01T00:00:00"
        )
        self.assertEqual(har_tool.shift_date_string("01/01/0001"), "01/01/0001")

    def test_anonymize_json_rounds_float_leaves(self) -> None:
        # Long decimal expansions keep their type but lose raw digit runs that scanners
        # can mistake for personal-number sequences.
        sanitizer = har_tool.Sanitizer()
        out = har_tool.anonymize_json(
            {"size": 0.0307099609375, "count": 42, "ratio": 1.5},
            None,
            sanitizer,
        )
        self.assertIsInstance(out["size"], float)
        self.assertEqual(out["size"], 0.0307)
        self.assertEqual(out["count"], 42)
        self.assertEqual(out["ratio"], 1.5)
        self.assertEqual(sanitizer.counts["numbers rounded"], 2)

    def test_pseudonyms_are_stable_across_instances(self) -> None:
        first = har_tool.Pseudonymizer()
        second = har_tool.Pseudonymizer()
        self.assertEqual(first.name_value("Anders Hansen"), second.name_value("Anders Hansen"))
        self.assertNotEqual(first.name_value("Anders Hansen"), "Anders Hansen")
        self.assertEqual(first.hashed_id("12345"), second.hashed_id("12345"))


class SanitizeTests(TempDirTestCase):
    def test_redacts_cookies_and_authorization(self) -> None:
        har, _stdout = self.sanitize()
        request = entries(har)[0]["request"]
        headers = {header["name"]: header["value"] for header in request["headers"]}
        self.assertEqual(headers["Cookie"], "REDACTED")
        self.assertEqual(headers["Authorization"], "REDACTED")
        self.assertEqual(request["cookies"][0]["value"], "REDACTED")
        response_headers = {
            header["name"]: header["value"] for header in entries(har)[0]["response"]["headers"]
        }
        self.assertEqual(response_headers["Set-Cookie"], "REDACTED")

    def test_redacts_secret_query_and_json_keys(self) -> None:
        har, _stdout = self.sanitize()
        query = {
            param["name"]: param["value"]
            for param in entries(har)[0]["request"]["queryString"]
        }
        self.assertEqual(query["state"], "REDACTED")
        self.assertEqual(query["code"], "REDACTED")
        self.assertEqual(query["week"], "49")
        body = json.loads(entries(har)[0]["response"]["content"]["text"])
        self.assertEqual(body["lessons"][0]["cpr"], "REDACTED")
        self.assertEqual(body["week"], 49)

    def test_redacts_jwt_and_token_values(self) -> None:
        har, _stdout = self.sanitize()
        jwt_param = entries(har)[3]["request"]["queryString"][0]
        self.assertEqual(jwt_param["name"], "jwt")
        self.assertEqual(jwt_param["value"], "REDACTED")
        post_headers = {
            header["name"]: header["value"] for header in entries(har)[1]["request"]["headers"]
        }
        self.assertEqual(post_headers["Cookie"], "REDACTED")

    def test_pseudonymises_names_stably(self) -> None:
        har, _stdout = self.sanitize()
        lesson = json.loads(entries(har)[0]["response"]["content"]["text"])["lessons"][0]
        me = json.loads(entries(har)[2]["response"]["content"]["text"])
        self.assertNotEqual(lesson["teacherName"], "Anders Hansen")
        self.assertEqual(lesson["teacherName"], me["name"])  # stable pseudonym
        self.assertNotIn("Søren", lesson["note"])
        self.assertNotIn("Møller", lesson["note"])

    def test_pseudonymises_whole_names_with_explicit_pii_terms(self) -> None:
        body = {"givenName": "Canarygiven Secondname", "familyName": "Canaryfamily"}
        raw = {"log": {"entries": [{"response": {"content": {
            "mimeType": "application/json", "text": json.dumps(body),
        }}}]}}
        terms = ["canarygiven", "canaryfamily"]
        cleaned, _ = har_tool.sanitize_har(raw, terms)
        output = json.loads(entries(cleaned)[0]["response"]["content"]["text"])
        self.assertEqual(len(output["givenName"].split()), 2)
        self.assertEqual(len(output["familyName"].split()), 1)
        for word in (*terms, "secondname"):
            self.assertNotIn(word, json.dumps(output).casefold())
        self.assertEqual(har_tool.verify_har(cleaned, terms), {})

    def test_pseudonymises_initials_and_redacts_email_and_cpr(self) -> None:
        har, _stdout = self.sanitize()
        me = json.loads(entries(har)[2]["response"]["content"]["text"])
        self.assertNotEqual(me["initials"], "AH")
        self.assertTrue(me["initials"].isupper())
        self.assertEqual(me["email"], "REDACTED")
        note = json.loads(entries(har)[0]["response"]["content"]["text"])["lessons"][0]["note"]
        self.assertNotIn("010190-1234", note)
        self.assertIn("REDACTED", note)

    def test_preserves_structure(self) -> None:
        har, _stdout = self.sanitize()
        original = json.loads(SYNTHETIC_HAR.read_text(encoding="utf-8"))
        self.assertEqual(len(entries(har)), len(entries(original)))
        for sanitized_entry, original_entry in zip(entries(har), entries(original)):
            self.assertEqual(
                sanitized_entry["request"]["method"], original_entry["request"]["method"]
            )
            self.assertEqual(
                sanitized_entry["response"]["status"], original_entry["response"]["status"]
            )
            self.assertEqual(
                sanitized_entry["request"]["url"].split("?")[0],
                original_entry["request"]["url"].split("?")[0],
            )
            self.assertEqual(sanitized_entry["timings"], original_entry["timings"])
        mime = entries(har)[6]["response"]["headers"][0]
        self.assertEqual(mime["value"], "image/png")

    def test_binary_body_redacted(self) -> None:
        har, _stdout = self.sanitize()
        self.assertEqual(entries(har)[6]["response"]["content"]["text"], "REDACTED-BINARY")

    def test_no_secret_or_personal_value_survives(self) -> None:
        har, stdout = self.sanitize()
        dumped = json.dumps(har, ensure_ascii=False)
        for original in (
            "SENTINEL",
            "Anders Hansen",
            "Søren Møller",
            "010190-1234",
            "anders.hansen@example.dk",
        ):
            self.assertNotIn(original, dumped)
            self.assertNotIn(original, stdout)

    def test_removes_private_har_metadata_and_cookie_names(self) -> None:
        raw = {
            "log": {
                "comment": "CANARY LOG",
                "_browser": "CANARY BROWSER",
                "creator": {"name": "Browser", "comment": "CANARY CREATOR"},
                "pages": [{
                    "id": "page1",
                    "title": "CANARY PAGE",
                    "comment": "CANARY PAGE COMMENT",
                    "pageTimings": {"onLoad": 34, "comment": "CANARY PAGE TIMINGS"},
                }],
                "entries": [{
                    "comment": "CANARY ENTRY",
                    "serverIPAddress": "192.0.2.1",
                    "connection": "CANARY CONNECTION",
                    "_initiator": {"stack": "CANARY STACK"},
                    "_securityDetails": {"subjectName": "CANARY SUBJECT"},
                    "_webSocketMessages": [{"type": "send", "data": "CANARY WS"}],
                    "timings": {"wait": 1, "comment": "CANARY TIMINGS"},
                    "request": {
                        "url": "https://fake-user:fake-pass@example.invalid/path?week=4",
                        "headers": [{
                            "name": "Referer",
                            "value": "//second-user:second-pass@example.invalid/source",
                            "comment": "CANARY HEADER",
                        }],
                        "queryString": [{"name": "week", "value": "4", "comment": "CANARY QUERY"}],
                        "cookies": [{"name": "cookie_for_34567", "value": "CANARY COOKIE"}],
                        "postData": {"comment": "CANARY POST"},
                    },
                    "response": {
                        "cookies": [{"name": "session_for_89012", "value": "CANARY SET COOKIE"}],
                        "redirectURL": "https://third-user:third-pass@example.invalid/next",
                        "content": {
                            "mimeType": "application/json",
                            "text": '{"nested":[{"comment":"CANARY JSON","_wireField":"kept"}]}',
                            "comment": "CANARY CONTENT",
                        },
                    },
                    "cache": {"afterRequest": {"comment": "CANARY CACHE"}},
                }],
            },
        }
        raw_findings = har_tool.verify_har(raw)
        raw_paths = " ".join(raw_findings)
        for key in ("title", "serverIPAddress", "connection", "_webSocketMessages", "cookies"):
            self.assertIn(f'["{key}"]', raw_paths)
        self.assertNotIn("CANARY", raw_paths)

        cleaned, _ = har_tool.sanitize_har(raw)
        dumped = json.dumps(cleaned)
        for value in ("CANARY", "192.0.2.1", "34567", "89012", "-pass", "-user"):
            self.assertNotIn(value, dumped)
        entry = entries(cleaned)[0]
        self.assertEqual(entry["request"]["url"], "https://example.invalid/path?week=4")
        self.assertEqual(entry["request"]["headers"][0]["value"], "//example.invalid/source")
        self.assertEqual(entry["response"]["redirectURL"], "https://example.invalid/next")
        self.assertEqual(entry["request"]["cookies"][0]["name"], "REDACTED")
        self.assertEqual(entry["response"]["cookies"][0]["name"], "REDACTED")
        self.assertEqual(cleaned["log"]["pages"][0], {"id": "page1", "pageTimings": {"onLoad": 34}})
        self.assertEqual(entry["timings"], {"wait": 1})
        self.assertIn("_wireField", entry["response"]["content"]["text"])
        self.assertEqual(har_tool.verify_har(cleaned), {})

    def test_multipart_redacts_secrets_files_and_capture_metadata(self) -> None:
        boundary = "RAW-BOUNDARY-CANARY"
        content_type = f'multipart/form-data; boundary="{boundary}"'
        body = (
            "CANARY PREAMBLE\r\n"
            f"--{boundary}\r\n"
            'Content-Disposition: form-data; name="csrfToken"\r\n\r\n'
            "CANARY SHORT TOKEN\r\n"
            f"--{boundary}\r\n"
            'Content-Disposition: form-data; name="document"; filename="CANARY-FILE.txt"\r\n'
            "X-Private: CANARY PART HEADER\r\n\r\n"
            "CANARY FILE CONTENT\r\n"
            f"--{boundary}\r\n"
            'Content-Disposition: form-data; name="mode"\r\n\r\n'
            "profile\r\n"
            f"--{boundary}--\r\n"
            "CANARY EPILOGUE"
        )
        for mime in ("multipart/form-data", content_type):
            with self.subTest(mime=mime):
                raw = {"log": {"entries": [{"request": {
                    "headers": [{"name": "Content-Type", "value": content_type}],
                    "postData": {
                        "mimeType": mime,
                        "text": body,
                        "params": [
                            {"name": "csrfToken", "value": "CANARY DUPLICATE TOKEN"},
                            {"name": "document", "fileName": "CANARY PARAM FILE",
                             "value": "CANARY PARAM CONTENT"},
                        ],
                    },
                }}]}}
                cleaned, _ = har_tool.sanitize_har(raw)
                self.assertNotIn("CANARY", json.dumps(cleaned))
                request = entries(cleaned)[0]["request"]
                post = request["postData"]
                self.assertEqual(request["headers"][0]["value"], post["mimeType"])
                parts = list(har_tool.multipart_parts(post["text"], [post["mimeType"]]))
                self.assertEqual(
                    [part.get_param("name", header="Content-Disposition") for part in parts],
                    ["csrfToken", "document", "mode"],
                )
                self.assertEqual(
                    [har_tool.part_text(part) for part in parts],
                    ["REDACTED", "REDACTED", "profile"],
                )
                self.assertEqual(parts[1].get_filename(), "REDACTED")
                self.assertEqual(har_tool.verify_har(cleaned), {})
        truncated = body.split(f"--{boundary}--", 1)[0]
        self.assertEqual(
            har_tool.Sanitizer().clean_multipart(truncated, [content_type]),
            ("REDACTED", "multipart/form-data"),
        )

    def test_summary_prints_counts_never_values(self) -> None:
        _har, stdout = self.sanitize()
        self.assertIn("redacted (counts only, never values):", stdout)
        self.assertIn("secret keys:", stdout)
        self.assertIn("cookie values:", stdout)
        self.assertRegex(stdout, r"names: \d+")

    def test_pii_terms_are_replaced_everywhere_including_hosts(self) -> None:
        out = self.tmp / "out.har"
        code, stdout, stderr = run_tool(
            ["sanitize", str(SYNTHETIC_HAR), str(out), "--pii", "unilogin", "--pii", "SCHOOL"]
        )
        self.assertEqual(code, 0, stderr)
        dumped = out.read_text(encoding="utf-8")
        self.assertNotIn("unilogin", dumped.lower())
        self.assertNotRegex(dumped, r"(?i)\bschool\.studica")
        self.assertIn("auth.pii1.example", dumped)
        self.assertIn("pii2.studica.example", dumped)
        self.assertRegex(stdout, r"pii terms: \d+")
        self.assertNotIn("unilogin", stdout.lower())

    def test_embedded_html_and_script_secrets_are_redacted(self) -> None:
        sanitizer = har_tool.Sanitizer()
        html_body = (
            '<form method="post" action="https://idp.example/acs">'
            '<input type="hidden" name="RelayState" value="SENTINEL-RELAY-0001" />'
            "<input type=hidden value='SENTINEL-SAML-0002' name='SAMLResponse'>"
            '<input type="hidden" name="flow" value="login" />'
            "</form><script>var cfg = { challenge: \"SENTINEL-CHAL-0003\", uuid: 'ok', "
            "mode: 'SENTINEL-MODE-NOT-SECRET' };</script>"
        )
        cleaned = sanitizer.clean_text_body(html_body)
        for sentinel in ("SENTINEL-RELAY-0001", "SENTINEL-SAML-0002", "SENTINEL-CHAL-0003"):
            self.assertNotIn(sentinel, cleaned)
        self.assertIn('name="flow" value="login"', cleaned)
        self.assertIn("SENTINEL-MODE-NOT-SECRET", cleaned)
        self.assertIn('action="https://idp.example/acs"', cleaned)
        self.assertEqual(sanitizer.counts["embedded secrets"], 3)

    def test_html_with_ampersands_and_entities_still_redacts_secrets(self) -> None:
        # `&` and `=` in HTML must never classify the body as URL-encoded form data: that
        # path skips `clean_embedded_secrets` and would leak the SAMLResponse verbatim.
        sanitizer = har_tool.Sanitizer()
        html_body = (
            '<form action="https://idp.example/?a=1&amp;b=2">'
            '<input name="SAMLResponse" value="TOP_SECRET_ASSERTION"></form>'
        )
        cleaned = sanitizer.clean_text_body(html_body)
        self.assertNotIn("TOP_SECRET_ASSERTION", cleaned)
        self.assertEqual(sanitizer.counts["embedded secrets"], 1)

    def test_html_starting_with_a_key_value_pair_is_not_form_data(self) -> None:
        # A body whose first token is `word=` (no space before the `=`) is still not a form
        # body; only the strict whole-body pair shape is.
        sanitizer = har_tool.Sanitizer()
        html_body = (
            "<title>x=1</title>"
            '<form action="https://idp.example/?a=1&amp;b=2">'
            '<input name="SAMLResponse" value="TOP_SECRET_ASSERTION"></form>'
        )
        cleaned = sanitizer.clean_text_body(html_body)
        self.assertNotIn("TOP_SECRET_ASSERTION", cleaned)

    def test_real_form_bodies_are_still_parsed_as_pairs(self) -> None:
        sanitizer = har_tool.Sanitizer()
        cleaned = sanitizer.clean_text_body("username=alice&password=hunter2&flow=login")
        self.assertNotIn("hunter2", cleaned)
        self.assertIn("username=alice", cleaned)
        self.assertIn("flow=login", cleaned)
        self.assertEqual(sanitizer.counts["secret keys"], 1)

    def test_pii_terms_longest_first_and_too_short_rejected(self) -> None:
        counts: har_tool.Counter[str] = har_tool.Counter()
        scrubbed = har_tool.scrub_pii_terms(
            {"a": ["Jane Doe and doe"]}, ["Doe", "Jane Doe"], counts
        )
        self.assertEqual(scrubbed, {"a": ["pii2 and pii1"]})
        self.assertEqual(counts["pii terms"], 2)
        code, _stdout, stderr = run_tool(
            ["sanitize", str(SYNTHETIC_HAR), str(self.tmp / "x.har"), "--pii", "ab"]
        )
        self.assertEqual(code, 2)
        self.assertIn("shorter than", stderr)
        self.assertNotIn("ab", stderr.replace("shorter", "").replace("than", ""))


class InventoryTests(TempDirTestCase):
    def inventory_output(self) -> str:
        code, stdout, stderr = run_tool(["inventory", str(SYNTHETIC_HAR)])
        self.assertEqual(code, 0, stderr)
        return stdout

    def test_table_templates_id_segments(self) -> None:
        output = self.inventory_output()
        self.assertIn("/api/schedule/{date}", output)
        self.assertIn("/api/lessons/{uuid}", output)
        self.assertIn("| GET | school.studica.example | `/api/me` | 200 |", output)
        self.assertIn("application/json", output)
        self.assertIn("image/png", output)

    def test_skeletons_have_types_not_values(self) -> None:
        output = self.inventory_output()
        self.assertIn('"title": "string"', output)
        self.assertIn('"id": "number"', output)
        self.assertNotIn("Matematik", output)
        self.assertNotIn("Anders", output)

    def test_shapes_deduplicated_per_endpoint(self) -> None:
        har = {
            "log": {
                "entries": [
                    {
                        "request": {"method": "GET", "url": "https://h.example/x", "headers": []},
                        "response": {
                            "status": 200,
                            "headers": [
                                {"name": "Content-Type", "value": "application/json"}
                            ],
                            "content": {
                                "size": 10,
                                "mimeType": "application/json",
                                "text": '{"a": 1}',
                            },
                        },
                    },
                    {
                        "request": {"method": "GET", "url": "https://h.example/x", "headers": []},
                        "response": {
                            "status": 200,
                            "headers": [
                                {"name": "Content-Type", "value": "application/json"}
                            ],
                            "content": {
                                "size": 10,
                                "mimeType": "application/json",
                                "text": '{"a": 2}',
                            },
                        },
                    },
                ]
            }
        }
        inventory = har_tool.build_inventory(har)
        shapes = inventory["shapes"][("GET", "/x")]
        self.assertEqual(len(shapes), 1)
        self.assertEqual(next(iter(shapes.values())), 2)
        rendered = har_tool.render_inventory(inventory)
        self.assertIn("2 response(s) with this shape.", rendered)
        self.assertIn("| GET | h.example | `/x` | 200 | application/json | 2 | 20 |", rendered)

    def test_sanitized_inventory_retains_secret_wire_shape_and_leaf_types(self) -> None:
        body = {
            "srpSalt": {"value": "CANARY SALT"},
            "proof": [{"value": 44}, True, None, [], {}, "CANARY PROOF"],
            "key": {},
            "nonce": "CANARY NONCE",
            "nested": {"cpr": 101901234, "ordinary": "keep"},
        }
        raw = {"log": {"entries": [{
            "request": {"method": "POST", "url": "https://example.invalid/synthetic"},
            "response": {"status": 200, "content": {
                "mimeType": "application/json", "text": json.dumps(body),
            }},
        }]}}
        sanitized, _ = har_tool.sanitize_har(raw)
        content = json.loads(entries(sanitized)[0]["response"]["content"]["text"])
        self.assertEqual(content["srpSalt"], {"value": "REDACTED"})
        self.assertEqual(content["proof"], [
            {"value": "REDACTED:number"}, "REDACTED:bool", "REDACTED:null", [], {}, "REDACTED",
        ])
        self.assertEqual(har_tool.sanitize_har(sanitized)[0], sanitized)
        output = har_tool.render_inventory(har_tool.build_inventory(sanitized))
        self.assertIn('"srpSalt": "<redacted object{value}>"', output)
        self.assertIn(
            '"proof": "<redacted array[object{value:number}, bool, null, array[], object{}, string]>"',
            output,
        )
        self.assertIn('"key": "<redacted object{}>"', output)
        self.assertIn('"nonce": "<redacted string>"', output)
        self.assertNotIn("CANARY", output)
        self.assertEqual(har_tool.verify_har(sanitized), {})

    def test_redirect_chain_shows_param_names_only(self) -> None:
        output = self.inventory_output()
        self.assertIn("## Redirect chain", output)
        self.assertIn("client_id&redirect_uri&state", output)
        self.assertIn("code&state", output)
        self.assertIn("--(302)-->", output)
        self.assertNotIn("SENTINEL", output)


class VerifyTests(TempDirTestCase):
    def test_sanitized_synthetic_capture_passes(self) -> None:
        self.sanitize()
        code, stdout, stderr = run_tool(["verify", str(self.tmp / "out.har"), "--pii", "canary"])
        self.assertEqual((code, stdout, stderr), (0, "findings: 0\n", ""))

    def test_reports_paths_and_counts_without_echoing_secrets_or_sensitive_keys(self) -> None:
        values = {
            "jwtText": f"prefix {SYNTHETIC_JWT} suffix",
            "hexText": "hex=abcdef0123456789abcdef0123456789",
            "baseText": "data " + "Ab1_" * 12,
            "mailText": "Contact example%40example.invalid",
            "cprText": "Number 010190-0000",
            "privateText": "My CANARY TERM",
            "CANARY TERM in a key": "present",
            "key@example.invalid": "present",
            "escaped": "nested@example.invalid",
        }
        text = json.dumps(values).replace("nested@", r"nested\u0040")
        path = self.tmp / "scan.har"
        path.write_text(json.dumps({"log": {"entries": [{
            "response": {"content": {"mimeType": "application/json", "text": text}}
        }]}}), encoding="utf-8")
        code, stdout, stderr = run_tool(["verify", str(path), "--pii", "canary term"])
        self.assertEqual(code, 1)
        self.assertEqual(stderr, "")
        expected = {
            "jwtText": "JWTs", "hexText": "long token-like strings",
            "baseText": "long token-like strings", "mailText": "emails",
            "cprText": "CPR-like numbers", "privateText": "PII terms", "escaped": "emails",
        }
        for key, category in expected.items():
            self.assertIn(f'["{key}"]: {category}: 1', stdout)
        self.assertIn("[<key 6>]", stdout)
        self.assertIn("[<key 7>]", stdout)
        for value in (*values.values(), "CANARY TERM", "example.invalid", "010190-0000"):
            self.assertNotIn(value, stdout)
        self.assertNotIn(str(path), stdout)

    def test_svg_path_coordinates_are_safe_but_svg_jwts_are_detected(self) -> None:
        svg = '<svg xmlns="http://www.w3.org/2000/svg"><path d="M12345678.123456789.12345"/></svg>'
        content = {"mimeType": "image/svg+xml", "text": svg}
        raw = {"log": {"entries": [{"response": {"content": content}}]}}
        self.assertEqual(har_tool.verify_har(raw), {})
        cleaned, _ = har_tool.sanitize_har(raw)
        self.assertEqual(entries(cleaned)[0]["response"]["content"]["text"], svg)

        content["text"] = svg.replace("</svg>", f"<desc>{SYNTHETIC_JWT}</desc></svg>")
        findings = har_tool.verify_har(raw)
        self.assertEqual(sum(counts["JWTs"] for counts in findings.values()), 1)
        cleaned, _ = har_tool.sanitize_har(raw)
        text = entries(cleaned)[0]["response"]["content"]["text"]
        self.assertIn("<desc>REDACTED</desc>", text)
        self.assertNotIn(SYNTHETIC_JWT, text)
        self.assertEqual(har_tool.verify_har(cleaned), {})

    def test_malformed_capture_reports_only_error_count(self) -> None:
        path = self.tmp / "private-name.har"
        path.write_text('{"CANARY":', encoding="utf-8")
        code, stdout, stderr = run_tool(["verify", str(path)])
        self.assertEqual((code, stdout, stderr), (2, "", "verification errors: 1\n"))

    def test_megabyte_body_with_no_at_sign_prefix_completes(self) -> None:
        path = self.tmp / "large.har"
        path.write_text(json.dumps({"log": {"entries": [{
            "response": {"content": {"mimeType": "text/javascript",
                                     "text": "a" * 2_000_000 + " contact example@example.invalid"}}
        }]}}), encoding="utf-8")
        result = subprocess.run(
            [sys.executable, "-I", str(SYNTHETIC_HAR.parents[1] / "har_tool.py"), "verify", str(path)],
            capture_output=True, text=True, timeout=10, check=False,
        )
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn("emails: 1", result.stdout)
        self.assertNotIn("example.invalid", result.stdout)


class FixtureTests(TempDirTestCase):
    def test_anonymises_names_dates_ids(self) -> None:
        fixture, _stdout = self.fixture()
        lesson = fixture["lessons"][0]
        self.assertNotEqual(lesson["teacherName"], "Anders Hansen")
        self.assertEqual(lesson["start"], "2026-11-16T08:00:00")
        self.assertEqual(lesson["end"], "2026-11-16T08:45:00")
        self.assertNotEqual(lesson["id"], 12345)

    def test_ids_hashed_consistently(self) -> None:
        fixture, _stdout = self.fixture()
        lesson = fixture["lessons"][0]
        self.assertEqual(lesson["id"], lesson["studentId"])  # same input id -> same output id
        self.assertIsInstance(lesson["id"], int)

    def test_rooms_kept(self) -> None:
        fixture, _stdout = self.fixture()
        self.assertEqual(fixture["lessons"][0]["room"], "A1.12")

    def test_free_text_note_is_replaced_by_neutral_text(self) -> None:
        fixture, _stdout = self.fixture()
        note = fixture["lessons"][0]["note"]
        self.assertNotIn("010190-1234", note)
        self.assertNotIn("har glemt bog", note)
        self.assertNotIn("Søren", note)
        self.assertTrue(note.startswith("Lorem ipsum"))

    def test_title_uses_fake_subject_and_note_does_not_survive(self) -> None:
        fixture, _stdout = self.fixture()
        self.assertIn(fixture["lessons"][0]["title"], har_tool.FAKE_SUBJECTS)
        self.assertNotEqual(fixture["lessons"][0]["title"], "Matematik")
        self.assertTrue(fixture["lessons"][0]["note"].startswith("Lorem ipsum"))

    def test_redacted_schedule_ids_become_unique_and_enums_neutral(self) -> None:
        sanitizer = har_tool.Sanitizer()
        fixture = har_tool.anonymize_json(
            {
                "sessions": [
                    {"sessionId": "REDACTED", "sessionEntityType": "REDACTED"},
                    {"sessionId": "REDACTED", "sessionEntityType": "REDACTED"},
                ]
            },
            None,
            sanitizer,
        )
        first, second = fixture["sessions"]
        self.assertNotEqual(first["sessionId"], "REDACTED")
        self.assertNotEqual(second["sessionId"], "REDACTED")
        self.assertNotEqual(first["sessionId"], second["sessionId"])
        self.assertEqual(first["sessionEntityType"], "Session")

    def test_school_fields_use_generic_placeholders(self) -> None:
        sanitizer = har_tool.Sanitizer()
        fixture = har_tool.anonymize_json(
            [{"schoolCode": "REDACTED", "schoolName": "A real school"}],
            None,
            sanitizer,
        )
        self.assertEqual(fixture[0]["schoolCode"], "<school-code>")
        self.assertEqual(fixture[0]["schoolName"], "School Example")

    def write_relation_har(self) -> Path:
        def entry(path: str, body: dict | list) -> dict:
            return {
                "request": {"method": "GET", "url": f"https://app.studica.dk{path}"},
                "response": {
                    "status": 200,
                    "content": {"mimeType": "application/json", "text": json.dumps(body)},
                },
            }

        def uuid(number: int) -> str:
            return f"00000000-0000-0000-0000-{number:012d}"

        sessions = [
            {
                "sessionId": uuid(100 + index),
                "title": f"Private title {index}",
                "teacherIds": [uuid(200 + index)],
                "subjectCourseIds": [uuid(300 + index)],
            }
            for index in range(3)
        ]
        courses = [
            {"id": uuid(300 + index), "name": f"Private course {index}"}
            for index in range(3)
        ]
        employees = [
            {
                "id": uuid(200 + index),
                "givenName": "Private",
                "surname": "Teacher",
                "initials": "PT",
            }
            for index in reversed(range(3))
        ]
        har = {
            "log": {
                "entries": [
                    entry(
                        "/api-programmes/SessionPlan",
                        {"sessions": [], "subjectCourses": [], "educationalProgrammes": []},
                    ),
                    entry(
                        "/api-programmes/SessionPlan",
                        {"sessions": sessions, "subjectCourses": courses, "educationalProgrammes": []},
                    ),
                    entry("/api-school-administration/EmployeeNames", employees[:1]),
                    entry("/api-school-administration/EmployeeNames", employees[1:]),
                ]
            }
        }
        path = self.tmp / "relations.har"
        path.write_text(json.dumps(har), encoding="utf-8")
        return path

    def run_fixture_options(self, source: Path, match: str, output: Path, **options) -> None:
        args = argparse.Namespace(
            input=source,
            output=output,
            allow_repo=False,
            match=match,
            pii=[],
            index=options.get("index", 0),
            max_records=options.get("max_records"),
            related_to=options.get("related_to", []),
            all_matching=options.get("all_matching", False),
        )
        self.assertEqual(har_tool.cmd_fixture(args), 0)

    def test_fixture_index_and_record_limit_preserve_course_joins(self) -> None:
        source = self.write_relation_har()
        output = self.tmp / "sessions.json"
        self.run_fixture_options(source, "SessionPlan", output, index=1, max_records=2)
        fixture = json.loads(output.read_text(encoding="utf-8"))
        self.assertEqual(len(fixture["sessions"]), 2)
        self.assertEqual(len(fixture["subjectCourses"]), 2)
        session_course_ids = {
            course_id
            for session in fixture["sessions"]
            for course_id in session["subjectCourseIds"]
        }
        self.assertEqual({course["id"] for course in fixture["subjectCourses"]}, session_course_ids)

    def test_fixture_related_filter_keeps_only_joining_lookup_records(self) -> None:
        source = self.write_relation_har()
        sessions_output = self.tmp / "sessions.json"
        employees_output = self.tmp / "employees.json"
        self.run_fixture_options(source, "SessionPlan", sessions_output, index=1, max_records=2)
        self.run_fixture_options(
            source,
            "EmployeeNames",
            employees_output,
            related_to=[sessions_output],
            max_records=10,
            all_matching=True,
        )
        sessions = json.loads(sessions_output.read_text(encoding="utf-8"))
        employees = json.loads(employees_output.read_text(encoding="utf-8"))
        teacher_ids = {
            teacher_id for session in sessions["sessions"] for teacher_id in session["teacherIds"]
        }
        self.assertEqual({employee["id"] for employee in employees}, teacher_ids)

    def test_fixture_with_uuid_ids(self) -> None:
        fixture, _stdout = self.fixture("lessons")
        self.assertNotEqual(fixture["id"], "3f8a2b1c-9d4e-4f6a-8b7c-2d5e6f7a8b9c")
        self.assertRegex(fixture["id"], r"^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$")

    def test_no_match_reports_captured_paths(self) -> None:
        out = self.tmp / "out.json"
        code, _stdout, stderr = run_tool(
            ["fixture", str(SYNTHETIC_HAR), "--match", "no-such-path", str(out)]
        )
        self.assertEqual(code, 2)
        self.assertIn("no request path matches", stderr)
        self.assertIn("/api/schedule/", stderr)
        self.assertFalse(out.exists())


class RepoGuardTests(TempDirTestCase):
    def make_fake_repo(self) -> Path:
        repo = self.tmp / "repo"
        (repo / ".git").mkdir(parents=True)
        return repo

    def test_fixture_refuses_output_inside_git_tree(self) -> None:
        repo = self.make_fake_repo()
        out = repo / "out.json"
        code, _stdout, stderr = run_tool(
            ["fixture", str(SYNTHETIC_HAR), "--match", "schedule", str(out)]
        )
        self.assertEqual(code, 2)
        self.assertIn("refusing to write", stderr)
        self.assertIn("outside the repository", stderr)
        self.assertFalse(out.exists())

    def test_fixture_allow_repo_flag_writes(self) -> None:
        repo = self.make_fake_repo()
        out = repo / "out.json"
        code, _stdout, stderr = run_tool(
            ["fixture", str(SYNTHETIC_HAR), "--match", "schedule", str(out), "--allow-repo"]
        )
        self.assertEqual(code, 0, stderr)
        self.assertTrue(out.exists())

    def test_sanitize_refuses_output_inside_git_tree(self) -> None:
        repo = self.make_fake_repo()
        out = repo / "out.har"
        code, _stdout, stderr = run_tool(["sanitize", str(SYNTHETIC_HAR), str(out)])
        self.assertEqual(code, 2)
        self.assertIn("refusing to write", stderr)
        self.assertFalse(out.exists())

    def test_output_outside_git_tree_is_fine(self) -> None:
        out = self.tmp / "out.json"
        code, _stdout, stderr = run_tool(
            ["fixture", str(SYNTHETIC_HAR), "--match", "schedule", str(out)]
        )
        self.assertEqual(code, 0, stderr)


class CliTests(unittest.TestCase):
    def test_top_level_help(self) -> None:
        stdout = io.StringIO()
        with contextlib.redirect_stdout(stdout), self.assertRaises(SystemExit) as raised:
            har_tool.main(["--help"])
        self.assertEqual(raised.exception.code, 0)
        self.assertIn("sanitize", stdout.getvalue())
        self.assertIn("inventory", stdout.getvalue())
        self.assertIn("verify", stdout.getvalue())
        self.assertIn("fixture", stdout.getvalue())

    def test_subcommand_help(self) -> None:
        for subcommand in ("sanitize", "inventory", "fixture", "verify"):
            stdout = io.StringIO()
            with contextlib.redirect_stdout(stdout), self.assertRaises(SystemExit) as raised:
                har_tool.main([subcommand, "--help"])
            self.assertEqual(raised.exception.code, 0)
            if subcommand in ("sanitize", "fixture"):
                self.assertIn("--allow-repo", stdout.getvalue())

    def test_invalid_har_is_reported(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            bad = Path(tmp) / "bad.har"
            bad.write_text("{not json", encoding="utf-8")
            out = Path(tmp) / "out.json"
            code, _stdout, stderr = run_tool(
                ["fixture", str(bad), "--match", "x", str(out)]
            )
            self.assertEqual(code, 2)
            self.assertIn("not valid JSON", stderr)


if __name__ == "__main__":
    unittest.main()
