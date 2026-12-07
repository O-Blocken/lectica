"""Unit tests for scripts/har_tool.py.

All HAR data is synthetic (scripts/tests/synthetic.har.json and in-memory fixtures built
here); no test reads a real capture. Run from the repository root with:

    python -I -m unittest discover -s scripts/tests
"""

from __future__ import annotations

import contextlib
import io
import json
import re
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

import har_tool  # noqa: E402  (path set up above)

SYNTHETIC_HAR = Path(__file__).resolve().parent / "synthetic.har.json"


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

    def test_pseudonymises_initials_email_and_cpr(self) -> None:
        har, _stdout = self.sanitize()
        me = json.loads(entries(har)[2]["response"]["content"]["text"])
        self.assertNotEqual(me["initials"], "AH")
        self.assertTrue(me["initials"].isupper())
        self.assertTrue(me["email"].endswith("@example.dk"))
        self.assertNotEqual(me["email"], "anders.hansen@example.dk")
        note = json.loads(entries(har)[0]["response"]["content"]["text"])["lessons"][0]["note"]
        self.assertNotIn("010190-1234", note)
        self.assertRegex(note, r"\b\d{6}[- ]\d{4}\b")  # CPR-like number keeps its shape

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

    def test_summary_prints_counts_never_values(self) -> None:
        _har, stdout = self.sanitize()
        self.assertIn("redacted (counts only, never values):", stdout)
        self.assertIn("secret keys:", stdout)
        self.assertIn("cookie values:", stdout)
        self.assertRegex(stdout, r"names: \d+")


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

    def test_redirect_chain_shows_param_names_only(self) -> None:
        output = self.inventory_output()
        self.assertIn("## Redirect chain", output)
        self.assertIn("client_id&redirect_uri&state", output)
        self.assertIn("code&state", output)
        self.assertIn("--(302)-->", output)
        self.assertNotIn("SENTINEL", output)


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

    def test_cpr_in_note_pseudonymised_keeps_format(self) -> None:
        fixture, _stdout = self.fixture()
        note = fixture["lessons"][0]["note"]
        self.assertNotIn("010190-1234", note)
        self.assertRegex(note, r"\b\d{6}-\d{4}\b")

    def test_title_and_note_survive_cleaning(self) -> None:
        fixture, _stdout = self.fixture()
        self.assertEqual(fixture["lessons"][0]["title"], "Matematik")
        self.assertIn("har glemt bog", fixture["lessons"][0]["note"])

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
        self.assertIn("fixture", stdout.getvalue())

    def test_subcommand_help(self) -> None:
        for subcommand in ("sanitize", "inventory", "fixture"):
            stdout = io.StringIO()
            with contextlib.redirect_stdout(stdout), self.assertRaises(SystemExit) as raised:
                har_tool.main([subcommand, "--help"])
            self.assertEqual(raised.exception.code, 0)
            if subcommand != "inventory":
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
