#!/usr/bin/env python3
"""Privacy-safe HAR tooling for mapping the undocumented Studica API.

Subcommands:
  sanitize  IN.har OUT.har   Redact secrets and personal data, keep structure.
  verify    IN.har           Check for residual secrets and personal data.
  inventory IN.har           Markdown endpoint table + JSON shape skeletons + redirect chain.
  fixture   IN.har --match PATH_REGEX OUT.json
                             Extract one JSON response body, anonymised for fixtures/.

Run with --help on any subcommand for details. Standard library only (Python 3.11+).

Raw and sanitised HARs belong OUTSIDE any git repository; `sanitize` and `fixture` refuse to
write inside a git working tree unless --allow-repo is passed.
"""

from __future__ import annotations

import argparse
import base64
import hashlib
import json
import re
import sys
from collections import Counter
from datetime import date, timedelta
from email import policy
from email.errors import MessageError
from email.message import EmailMessage
from email.parser import BytesParser
from html import unescape
from pathlib import Path
from typing import Any, Iterable, Sequence
from urllib.parse import parse_qsl, quote, unquote, urlencode, urlsplit, urlunsplit

REDACTED = "REDACTED"
REDACTED_BINARY = "REDACTED-BINARY"
REDACTED_TYPES = {
    REDACTED: "string",
    REDACTED_BINARY: "string",
    "REDACTED:number": "number",
    "REDACTED:bool": "bool",
    "REDACTED:null": "null",
}
HAR_PRIVATE_FIELDS = {"comment", "serverIPAddress", "connection"}
URL_HEADERS = {"location", "referer", "referrer", "content-location", "origin"}
MULTIPART = "multipart/form-data"

# Fixed offset applied to date-like values in `fixture` output, so relative structure (a
# school week stays a school week) survives while real dates disappear.
FIXED_DATE_OFFSET_DAYS = -21

# Fixture-only replacement vocabularies. Real lesson titles and teacher-written text must never
# cross the repository boundary, even after the HAR sanitizer's best-effort name pass.
FAKE_SUBJECTS = (
    "Matematik A",
    "Dansk A",
    "Engelsk A",
    "Fysik B",
    "Kemi B",
    "Biologi B",
)
LOREM = "Lorem ipsum dolor sit amet, consectetur adipiscing elit. "

FREE_TEXT_KEYS = frozenset(
    {
        "comment",
        "description",
        "englishdescription",
        "evaluationformdescription",
        "leveldescription",
        "markingscaledescription",
        "marktypedescription",
        "note",
        "notes",
        "studentremark",
        "subjectcategorydescription",
    }
)
# Closed vocabulary fields are structure, not teacher/student-authored text. Keep their values
# so fixtures still exercise enum handling; every other non-special string becomes neutral text.
ENUM_VALUE_KEYS = frozenset(
    {
        "activitytype",
        "entitytype",
        "evaluationform",
        "examtype",
        "groupentitytype",
        "level",
        "leveltype",
        "permission",
        "permissions",
        "resource",
        "rolename",
        "roles",
        "scope",
        "specialabbreviation",
        "subjectcategory",
        "subgrouptype",
        "tokentype",
    }
)

# ---------------------------------------------------------------------------
# Secret detection
# ---------------------------------------------------------------------------

# Words that make a key look secret. Matching is word-based: a key matches when any word of
# its camelCase/snake_case/dash decomposition is listed here.
SECRET_KEY_WORDS = frozenset(
    {
        "token",
        "code",
        "state",
        "nonce",
        "session",
        "password",
        "passwd",
        "pwd",
        "auth",
        "authorization",
        "saml",
        "assertion",
        "jwt",
        "csrf",
        "xsrf",
        "verifier",
        "challenge",
        "sid",
        "cpr",
        "secret",
        "key",
        "sig",
        "signature",
        "ticket",
        "bearer",
        "credential",
        "credentials",
        "cookie",
        "cookies",
        "salt",
        "proof",
        "otp",
        "hash",
    }
)

# Keys that contain a secret-looking word but are known NOT to be secrets. Values of these
# survive sanitisation (research value: error codes, room codes, ...).
SAFE_KEY_ALLOWLIST = frozenset(
    {
        "roomcode",
        "coursecode",
        "classcode",
        "subjectcode",
        "teamcode",
        "holdcode",
        "zipcode",
        "postcode",
        "countrycode",
        "languagecode",
        "areacode",
        "statuscode",
        "errorcode",
        "weekdaycode",
        "modulecode",
        "activitycode",
        "institutioncode",
        "municipalitycode",
    }
)

# Keys whose string values are names or emails (whole-value pseudonymisation).
NAME_KEY_WORDS = frozenset({"name", "names", "navn", "navne", "initial", "initials"})
EMAIL_KEY_WORDS = frozenset({"email", "emails", "mail", "mails"})
# Keys whose values are identifiers (hashed consistently by `fixture`).
ID_KEY_WORDS = frozenset({"id", "ids", "uuid", "guid", "ident", "identifier"})

_WORD_SPLIT_RE = re.compile(r"[A-Z]{1,256}(?![a-z])|[A-Z][a-z]{1,256}|[a-z]{1,256}|[0-9]{1,256}")
JWT_RE = re.compile(
    r"(?<![A-Za-z0-9_-])(?P<header>[A-Za-z0-9_-]{8,4096})\.[A-Za-z0-9_-]{8,65536}\."
    r"[A-Za-z0-9_-]{4,4096}(?![A-Za-z0-9_-])"
)
UUID_RE = re.compile(
    r"^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$"
)
HEX_CHARS = frozenset("0123456789abcdefABCDEF")
TOKEN_CHARS = frozenset("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/_-")
TOKEN_RUN_RE = re.compile(r"[A-Za-z0-9+/_-]{32,4096}")
USERINFO_RE = re.compile(r"""(//)[^\s/?#@<>"']{1,4096}@""")
FORM_BODY_RE = re.compile(
    # The whole body must look like URL-encoded pairs. Anything else (HTML, script, JSON-ish
    # text) goes through the embedded-secret cleaners instead: key=value alone is not enough,
    # because HTML and JavaScript routinely start with a `word=` assignment too.
    r"\A[^=&\s<>\"']{1,512}=[^&\s<>\"']{0,4096}"
    r"(?:&[^=&\s<>\"']{1,512}=[^&\s<>\"']{0,4096})*\Z"
)
HTML_ENTITY_RE = re.compile(r"&(?:#[0-9]{1,10}|#[xX][0-9A-Fa-f]{1,8}|[A-Za-z][A-Za-z0-9]{0,31});?")

# Secrets embedded in HTML/script bodies (bounded quantifiers: bodies can be megabytes of JS).
HTML_INPUT_RE = re.compile(r"<input\b[^>]{0,4096}>", re.IGNORECASE)
HTML_NAME_ATTR_RE = re.compile(
    r"""(?<![\w-])name\s{0,32}=\s{0,32}(?:"(?P<n1>[^"]{0,512})"|'(?P<n2>[^']{0,512})'|(?P<n3>[^\s>"']{1,512}))""",
    re.IGNORECASE,
)
HTML_VALUE_ATTR_RE = re.compile(
    r"""(?<![\w-])value\s{0,32}=\s{0,32}(?:"(?P<v1>[^"]{0,65536})"|'(?P<v2>[^']{0,65536})'|(?P<v3>[^\s>"']{1,65536}))""",
    re.IGNORECASE,
)
INLINE_ASSIGNMENT_RE = re.compile(
    r"""(?<![A-Za-z0-9_$.-])(?P<name>[A-Za-z_$][A-Za-z0-9_$.-]{1,60})["']?\s{0,4}[:=]\s{0,4}(?P<q>["'])"""
    r"""(?P<value>[^"'<>\s]{1,65536})(?P=q)"""
)


def key_words(key: str) -> list[str]:
    """Splits a key into lowercase words: "x-csrf-Token" -> ["x", "csrf", "token"]."""
    return [word.lower() for word in _WORD_SPLIT_RE.findall(key)]


def _normalized_key(key: str) -> str:
    return re.sub(r"[^a-z0-9]", "", key.lower())


def is_secret_key(key: str) -> bool:
    """True when a header/parameter/JSON key looks like it names a secret."""
    normalized = _normalized_key(key)
    if normalized in SAFE_KEY_ALLOWLIST:
        return False
    return any(word in SECRET_KEY_WORDS for word in key_words(key))


def has_jwt_header(match: re.Match[str]) -> bool:
    """Distinguish JWT candidates from dotted text such as SVG path coordinates."""
    header = match["header"]
    padded = header + "=" * (-len(header) % 4)
    try:
        decoded = base64.urlsafe_b64decode(padded).decode("utf-8")
        return isinstance(json.loads(decoded), dict)
    except (ValueError, RecursionError):
        return False


def looks_secret_value(value: str) -> bool:
    """True for JWT-shaped or long base64/hex strings (conservative value-shape check)."""
    text = value.strip()
    jwt = JWT_RE.fullmatch(text)
    if jwt is not None and has_jwt_header(jwt):
        return True
    if len(text) >= 32 and HEX_CHARS.issuperset(text):
        return True
    unpadded = text.rstrip("=")
    if len(text) >= 40 and TOKEN_CHARS.issuperset(unpadded):
        return text.endswith("=") or (
            any(char.isupper() for char in text)
            and any(char.islower() for char in text)
            and any(char.isdigit() for char in text)
        )
    return False


def secret_spans(text: str) -> Iterable[tuple[int, int]]:
    """Find token-like runs in free text, extending long runs without regex backtracking."""
    pos = 0
    while match := TOKEN_RUN_RE.search(text, pos):
        start, end = match.span()
        while end < len(text) and text[end] in TOKEN_CHARS:
            end += 1
        while end < len(text) and text[end] == "=":
            end += 1
        pos = end
        if looks_secret_value(text[start:end]):
            yield start, end


def decode_entities(text: str) -> str:
    return HTML_ENTITY_RE.sub(lambda match: unescape(match.group()), text)


def redact_spans(text: str, spans: Iterable[tuple[int, int]]) -> str:
    pieces = []
    end = 0
    for start, stop in spans:
        pieces.extend((text[end:start], REDACTED))
        end = stop
    if not pieces:
        return text
    pieces.append(text[end:])
    return "".join(pieces)


# ---------------------------------------------------------------------------
# Personal data detection (conservative)
# ---------------------------------------------------------------------------

EMAIL_RE = re.compile(
    r"(?<![A-Za-z0-9._%+-])[A-Za-z0-9._%+-]{1,64}@[A-Za-z0-9][A-Za-z0-9.-]{0,252}\.[A-Za-z]{2,63}"
)
CPR_RE = re.compile(r"(?<!\d)(\d{2})(\d{2})(\d{2})([-\s]?)(\d{4})(?!\d)")

DANISH_FIRST_NAMES = [
    "Anders",
    "Annette",
    "Anne",
    "Birgitte",
    "Bo",
    "Brian",
    "Camilla",
    "Carsten",
    "Charlotte",
    "Christian",
    "Christina",
    "Daniel",
    "David",
    "Dorthe",
    "Emil",
    "Erik",
    "Eva",
    "Finn",
    "Frederik",
    "Gitte",
    "Hanne",
    "Hans",
    "Henrik",
    "Ida",
    "Inge",
    "Jakob",
    "Jan",
    "Jesper",
    "Johan",
    "Jonas",
    "Julie",
    "Karsten",
    "Kasper",
    "Katrine",
    "Kim",
    "Kirsten",
    "Lars",
    "Lasse",
    "Line",
    "Lotte",
    "Mads",
    "Maja",
    "Malene",
    "Marianne",
    "Marie",
    "Martin",
    "Mathias",
    "Mette",
    "Michael",
    "Morten",
    "Nadia",
    "Niels",
    "Ole",
    "Per",
    "Peter",
    "Pia",
    "Rasmus",
    "Rikke",
    "Sanne",
    "Signe",
    "Silas",
    "Simon",
    "Sofie",
    "Stig",
    "Sune",
    "Susanne",
    "Søren",
    "Thomas",
    "Tina",
    "Torben",
    "Tove",
    "Trine",
    "Ulla",
    "Vibeke",
    "Viktor",
]

DANISH_LAST_NAMES = [
    "Andersen",
    "Bak",
    "Bech",
    "Bendsen",
    "Berg",
    "Christensen",
    "Dahl",
    "Eriksen",
    "Friis",
    "Hansen",
    "Holm",
    "Jacobsen",
    "Jensen",
    "Johansen",
    "Jørgensen",
    "Kirkegaard",
    "Knudsen",
    "Kristensen",
    "Krogh",
    "Kruse",
    "Larsen",
    "Madsen",
    "Mortensen",
    "Møller",
    "Nielsen",
    "Nygaard",
    "Olsen",
    "Pedersen",
    "Petersen",
    "Poulsen",
    "Rasmussen",
    "Schmidt",
    "Skov",
    "Sørensen",
    "Thomsen",
    "Toft",
    "Vestergaard",
    "Villadsen",
]

_FIRST_NAME_PATTERN = "|".join(DANISH_FIRST_NAMES)
_LAST_NAME_PATTERN = "|".join(DANISH_LAST_NAMES)
# One pass, so replacement output is never re-scanned: "First Last [Last]" as a whole, or a
# standalone known last name.
NAME_RE = re.compile(
    rf"\b({_FIRST_NAME_PATTERN})((?:\s{{1,32}}(?:{_LAST_NAME_PATTERN})){{0,2}})\b"
    rf"|\b({_LAST_NAME_PATTERN})\b"
)

# Value shapes.
ROOM_RE = re.compile(
    r"^(?:[A-ZÆØÅ]{1,2}\d{1,3}(?:[.-]\d{1,3})?|\d{1,2}\.\d{2,3}|[A-ZÆØÅ]-\d{1,3})$"
)
INITIALS_RE = re.compile(r"^(?:[A-ZÆØÅ]{2,4}|(?:[A-ZÆØÅ]\.){2,4})$")
ISO_DATE_RE = re.compile(r"^(\d{4})-(\d{2})-(\d{2})$")
ISO_TIME_RE = re.compile(r"^\d{2}:\d{2}(?::\d{2}(?:\.\d{1,32})?)?$")
ISO_DATETIME_RE = re.compile(
    r"^(\d{4})-(\d{2})-(\d{2})([T ]\d{2}:\d{2}:\d{2}(?:\.\d{1,32})?(?:Z|[+-]\d{2}:?\d{2})?)$"
)
DK_DATE_RE = re.compile(r"^(\d{1,2})[./](\d{1,2})[./](\d{4})$")


# ---------------------------------------------------------------------------
# Deterministic pseudonyms (same input -> same output, across runs)
# ---------------------------------------------------------------------------


class Pseudonymizer:
    """Maps original values to stable fake values via SHA-256 (never reversible in output)."""

    def __init__(self) -> None:
        self._cache: dict[tuple[str, str], str] = {}

    @staticmethod
    def _index(namespace: str, value: str, modulus: int) -> int:
        digest = hashlib.sha256(f"{namespace}|{value}".encode("utf-8")).digest()
        return int.from_bytes(digest[:8], "big") % modulus

    def _pick(self, namespace: str, original: str, options: Sequence[str]) -> str:
        cache_key = (namespace, original)
        if cache_key in self._cache:
            return self._cache[cache_key]
        index = self._index(namespace, original, len(options))
        chosen = options[index]
        if chosen == original:  # never return the original as its own pseudonym
            chosen = options[(index + 1) % len(options)]
        self._cache[cache_key] = chosen
        return chosen

    def first_name(self, original: str = "") -> str:
        return self._pick("first", original, DANISH_FIRST_NAMES)

    def last_name(self, original: str = "") -> str:
        return self._pick("last", original, DANISH_LAST_NAMES)

    def name_value(self, original: str) -> str:
        """Whole-value name pseudonym, keeping word count and rough casing shape."""
        words = original.split()
        if not words:
            return original
        if INITIALS_RE.match(original.strip()):
            return self.initials(original)
        out: list[str] = []
        for position, word in enumerate(words):
            if position == 0:
                out.append(self.first_name(word))
            else:
                out.append(self.last_name(word))
        return " ".join(out)

    def initials(self, original: str) -> str:
        """'ABH' / 'A.B.H.' -> same-length fake initials in ABC style."""
        letters = [char for char in original if char.isalpha()]
        replacement = [
            "ABCDEFGHIJKLMNOPQRSTUVWXYZ"[self._index(f"initial{i}", original, 26)]
            for i in range(len(letters))
        ]
        out: list[str] = []
        letter_index = 0
        for char in original:
            if char.isalpha():
                out.append(replacement[letter_index])
                letter_index += 1
            else:
                out.append(char)
        return "".join(out)

    def subject(self, original: str) -> str:
        return self._pick("fixture-subject", original, FAKE_SUBJECTS)

    def hashed_id(self, original: str) -> str:
        """Stable fake id in the same shape as the original (numeric/uuid/other)."""
        if original.isdigit():
            width = len(original)
            lower_bound = 10 ** (width - 1) if width > 1 else 0
            span = 9 * lower_bound if width > 1 else 10
            value = lower_bound + self._index("id-num", original, span)
            fake = f"{value:0{width}d}"
            return fake if fake != original else f"{lower_bound + (value - lower_bound + 1) % span:0{width}d}"
        if UUID_RE.match(original):
            hex_digits = hashlib.sha256(f"id-uuid|{original}".encode("utf-8")).hexdigest()[:32]
            fake = (
                f"{hex_digits[0:8]}-{hex_digits[8:12]}-{hex_digits[12:16]}-"
                f"{hex_digits[16:20]}-{hex_digits[20:32]}"
            )
            return fake if fake != original else self.hashed_id(original + "#")
        digest = hashlib.sha256(f"id-str|{original}".encode("utf-8")).hexdigest()
        alphabet = "abcdefghijklmnopqrstuvwxyz0123456789"
        fake = "".join(
            alphabet[self._index(f"id-char{i}", original, len(alphabet))]
            for i in range(max(len(original), 8))
        )
        return fake[: max(len(original), 8)]


# ---------------------------------------------------------------------------
# Value cleaning
# ---------------------------------------------------------------------------


def looks_like_room(value: str) -> bool:
    return bool(ROOM_RE.match(value.strip()))


def looks_like_date(value: str) -> bool:
    return bool(ISO_DATE_RE.match(value) or ISO_DATETIME_RE.match(value) or DK_DATE_RE.match(value))


def shift_date_string(value: str) -> str:
    """Shifts a date/datetime string by the fixed offset, keeping its format.

    A date whose shift would leave the representable range (e.g. the .NET
    `0001-01-01` sentinel in min/max fields) is returned unchanged: such
    boundary sentinel dates carry no personal information.
    """
    offset = timedelta(days=FIXED_DATE_OFFSET_DAYS)
    match = ISO_DATE_RE.match(value)
    if match:
        year, month, day = (int(part) for part in match.groups())
        try:
            return (date(year, month, day) + offset).isoformat()
        except (ValueError, OverflowError):
            return value
    match = ISO_DATETIME_RE.match(value)
    if match:
        year, month, day = (int(part) for part in match.groups()[:3])
        tail = match.group(4)
        try:
            return f"{(date(year, month, day) + offset).isoformat()}{tail}"
        except (ValueError, OverflowError):
            return value
    match = DK_DATE_RE.match(value)
    if match:
        day, month, year = (int(part) for part in match.groups())
        try:
            shifted = date(year, month, day) + offset
        except (ValueError, OverflowError):
            return value
        return f"{shifted.day:02d}/{shifted.month:02d}/{shifted.year}"
    return value


class HarToolError(Exception):
    """User-facing failure (bad input, refused output path, ...)."""


# ---------------------------------------------------------------------------
# Sanitisation
# ---------------------------------------------------------------------------


class Sanitizer:
    """Redacts secrets and pseudonymises personal data while keeping HAR structure."""

    def __init__(self, pii_terms: Sequence[str] = ()) -> None:
        self.counts: Counter[str] = Counter()
        self.pseudo = Pseudonymizer()
        self.pii = pii_patterns(pii_terms)

    def clean_string(self, value: str, key: str | None = None) -> str:
        """Clean one value, pseudonymising names and redacting other identifiers."""
        if value in REDACTED_TYPES:
            return value
        if key is not None and NAME_KEY_WORDS.intersection(key_words(key)):
            self.counts["names"] += 1
            pseudonym = self.pseudo.name_value(value)
            return scrub_terms(pseudonym, self.pii, self.counts)
        return self.clean_free_text(value)

    def clean_identifiers(self, value: str) -> str:
        def replace_cpr(match: re.Match[str]) -> str:
            if not plausible_cpr(match):
                return match.group(0)
            self.counts["cpr-like numbers"] += 1
            return REDACTED

        def token_spans(text: str) -> Iterable[tuple[int, int]]:
            for span in secret_spans(text):
                self.counts["secret-shaped values"] += 1
                yield span

        def replace_jwt(match: re.Match[str]) -> str:
            if not has_jwt_header(match):
                return match.group()
            self.counts["secret-shaped values"] += 1
            return REDACTED

        value, userinfo_count = USERINFO_RE.subn(r"\1", value)
        if userinfo_count:
            self.counts["URL credentials"] += userinfo_count
        value = JWT_RE.sub(replace_jwt, value)
        value, email_count = EMAIL_RE.subn(REDACTED, value)
        if email_count:
            self.counts["emails"] += email_count
        value = CPR_RE.sub(replace_cpr, redact_spans(value, token_spans(value)))
        return scrub_terms(value, self.pii, self.counts)

    def clean_free_text(self, value: str) -> str:
        return self.clean_names(self.clean_identifiers(value))

    def clean_names(self, value: str) -> str:
        def replace_name(match: re.Match[str]) -> str:
            self.counts["names"] += 1
            if match.group(1) is not None:
                return self.pseudo.name_value(match.group(0))
            return self.pseudo.last_name(match.group(3))

        return NAME_RE.sub(replace_name, value)

    def named_value(self, value: Any, name: str) -> Any:
        if is_secret_key(name):
            self.counts["secret keys"] += 1
            return self.clean_json(value, redact=True)
        return self.clean_json(value, name)

    def clean_params(self, params: Iterable[dict[str, Any]]) -> list[dict[str, Any]]:
        out = []
        for param in params:
            name = str(param.get("name", ""))
            entry = dict(param)
            if "name" in entry:
                entry["name"] = self.clean_identifiers(name)
            if "fileName" in entry:
                self.counts["multipart files"] += 1
                entry["fileName"] = REDACTED
                if "value" in entry:
                    entry["value"] = self.clean_json(entry["value"], redact=True)
            elif "value" in entry:
                entry["value"] = self.named_value(entry["value"], name)
            out.append(entry)
        return out

    def clean_headers(self, headers: Iterable[dict[str, Any]]) -> list[dict[str, Any]]:
        out = []
        for header in headers:
            name = str(header.get("name", ""))
            entry = dict(header)
            if "name" in entry:
                entry["name"] = self.clean_identifiers(name)
            if "value" in entry:
                value = entry["value"]
                if isinstance(value, str) and name.lower() in URL_HEADERS:
                    entry["value"] = self.clean_url(value)
                elif not (
                    isinstance(value, str) and name.lower() == "content-type"
                    and media_type(value) == MULTIPART
                ):
                    entry["value"] = self.named_value(value, name)
            out.append(entry)
        return out

    def clean_cookie_list(self, cookies: Iterable[dict[str, Any]]) -> list[dict[str, Any]]:
        out = []
        for cookie in cookies:
            entry = dict(cookie)
            for key, category in (("name", "cookie names"), ("value", "cookie values")):
                if key in entry:
                    self.counts[category] += 1
                    entry[key] = self.clean_json(entry[key], redact=True)
            for key in ("domain", "path"):
                if isinstance(entry.get(key), str):
                    entry[key] = self.clean_url(entry[key])
            out.append(entry)
        return out

    def clean_json(self, value: Any, key: str | None = None, *, redact: bool = False) -> Any:
        if isinstance(value, dict):
            out: dict[str, Any] = {}
            collisions: Counter[str] = Counter()
            for child_key, item in value.items():
                private = is_secret_key(child_key) or child_key == "comment"
                if private and not redact:
                    self.counts["secret keys"] += 1
                base = cleaned_key = self.clean_identifiers(child_key)
                while cleaned_key in out:
                    collisions[base] += 1
                    cleaned_key = f"{base}#{collisions[base]}"
                out[cleaned_key] = self.clean_json(item, child_key, redact=redact or private)
            return out
        if isinstance(value, list):
            return [self.clean_json(item, key, redact=redact) for item in value]
        if isinstance(value, str):
            if redact:
                return value if value in REDACTED_TYPES else REDACTED
            return self.clean_string(value, key)
        if not redact and isinstance(value, int) and not isinstance(value, bool):
            match = CPR_RE.fullmatch(str(value))
            if match and plausible_cpr(match):
                self.counts["cpr-like numbers"] += 1
                redact = True
        return f"REDACTED:{json_scalar_type(value)}" if redact else value

    def clean_text_body(self, text: str, mime: str = "") -> str:
        """Clean an embedded JSON, URL-encoded form, HTML, script or plain text body."""
        is_json = mime.endswith(("/json", "+json"))
        if is_json or text.lstrip().startswith(("{", "[")):
            try:
                return json.dumps(self.clean_json(json.loads(text)), ensure_ascii=False)
            except (ValueError, RecursionError):
                if is_json:
                    return REDACTED
        stripped = text.strip()
        if mime == "application/x-www-form-urlencoded" or (
            not mime and FORM_BODY_RE.match(stripped)
        ):
            return urlencode([
                (self.clean_identifiers(name), self.named_value(value, name))
                for name, value in parse_qsl(stripped, keep_blank_values=True)
            ])
        cleaned = self.clean_free_text(self.clean_embedded_secrets(text))
        decoded = decode_entities(unquote(cleaned))
        if decoded != cleaned and self.clean_identifiers(decoded) != decoded:
            return REDACTED
        return cleaned

    def clean_embedded_secrets(self, text: str) -> str:
        """Redacts secrets embedded in HTML or script text: hidden-input values of secret-named
        fields (SAML auto-submit forms carry RelayState/SAMLResponse this way) and inline
        `name: "value"` / `name = 'value'` assignments whose name is secret-looking."""

        def replace_input(match: re.Match[str]) -> str:
            tag = match.group(0)
            name_match = HTML_NAME_ATTR_RE.search(tag)
            value_match = HTML_VALUE_ATTR_RE.search(tag)
            if not value_match:
                return tag
            value = value_match.group("v1") or value_match.group("v2") or value_match.group("v3") or ""
            name = (name_match.group("n1") or name_match.group("n2") or name_match.group("n3") or "") if name_match else ""
            if not value or value in REDACTED_TYPES or not (is_secret_key(decode_entities(name)) or looks_secret_value(decode_entities(value))):
                return tag
            self.counts["embedded secrets"] += 1
            quote = '"' if value_match.group("v1") is not None else ("'" if value_match.group("v2") is not None else "")
            return tag[: value_match.start()] + f"value={quote}{REDACTED}{quote}" + tag[value_match.end() :]

        def replace_assignment(match: re.Match[str]) -> str:
            if not is_secret_key(match.group("name")) or match.group("value") in REDACTED_TYPES:
                return match.group(0)
            self.counts["embedded secrets"] += 1
            return match.group(0)[: match.start("value") - match.start()] + REDACTED + match.group(0)[
                match.end("value") - match.start() :
            ]

        out = HTML_INPUT_RE.sub(replace_input, text) if "<input" in text.lower() else text
        return INLINE_ASSIGNMENT_RE.sub(replace_assignment, out)

    def clean_url(self, url: str) -> str:
        """Keep URL structure while redacting userinfo, query values and identifiers."""
        try:
            parts = urlsplit(url)
        except ValueError:
            self.counts["invalid URLs"] += 1
            return REDACTED

        def clean_component(component: str, *, safe: str = "") -> str:
            decoded = unquote(component)
            cleaned = self.clean_free_text(decoded)
            return component if cleaned == decoded else quote(cleaned, safe=safe)

        if "@" in parts.netloc:
            self.counts["URL credentials"] += 1
        host = self.clean_identifiers(parts.netloc.rsplit("@", 1)[-1])
        path = "/".join(clean_component(segment) for segment in parts.path.split("/"))
        query = urlencode([
            (self.clean_identifiers(name), self.named_value(value, name))
            for name, value in parse_qsl(parts.query, keep_blank_values=True)
        ])
        if FORM_BODY_RE.match(unquote(parts.fragment)):
            fragment = self.clean_text_body(parts.fragment, "application/x-www-form-urlencoded")
        else:
            fragment = clean_component(parts.fragment, safe="!$&'()*+,;=:@/?")
        self.counts["urls scrubbed"] += 1
        return urlunsplit((parts.scheme, host, path, query, fragment))

    # -- HAR entry level ---------------------------------------------------

    def sanitize_entry(self, entry: dict[str, Any]) -> dict[str, Any]:
        entry = dict(entry)
        request = dict(entry.get("request", {}))
        if "url" in request:
            request["url"] = self.clean_url(str(request["url"]))
        if "queryString" in request:
            request["queryString"] = self.clean_params(request["queryString"])
        if "headers" in request:
            request["headers"] = self.clean_headers(request["headers"])
        if "cookies" in request:
            request["cookies"] = self.clean_cookie_list(request["cookies"])
        if "postData" in request:
            request["postData"] = self.clean_body(request["postData"], request.get("headers", []))
        entry["request"] = request

        response = dict(entry.get("response", {}))
        if "headers" in response:
            response["headers"] = self.clean_headers(response["headers"])
        if "cookies" in response:
            response["cookies"] = self.clean_cookie_list(response["cookies"])
        if "redirectURL" in response and response["redirectURL"]:
            response["redirectURL"] = self.clean_url(str(response["redirectURL"]))
        if "content" in response:
            response["content"] = self.clean_body(response["content"], response.get("headers", []))
        entry["response"] = response
        return entry

    def clean_body(self, body: dict[str, Any], headers: list[dict[str, Any]]) -> dict[str, Any]:
        body = dict(body)
        header_types = [
            header for header in headers if str(header.get("name", "")).lower() == "content-type"
        ]
        content_types = [str(body.get("mimeType", ""))]
        content_types.extend(str(header.get("value", "")) for header in header_types)
        mime = next((media_type(value) for value in content_types if value), "")
        multipart_types = [value for value in content_types if media_type(value) == MULTIPART]
        if "params" in body:
            body["params"] = self.clean_params(body["params"])
        if body.get("encoding") == "base64":
            self.counts["binary bodies"] += 1
            body["text"] = REDACTED_BINARY
        if multipart_types:
            clean_type = MULTIPART
            if body.get("text") and body["text"] not in (REDACTED, REDACTED_BINARY):
                body["text"], clean_type = self.clean_multipart(str(body["text"]), multipart_types)
            body["mimeType"] = clean_type
            for header in header_types:
                header["value"] = clean_type
        elif body.get("text") and body.get("encoding") != "base64":
            body["text"] = self.clean_text_body(str(body["text"]), mime)
        return body

    def clean_multipart(self, text: str, content_types: list[str]) -> tuple[str, str]:
        """Rebuild form parts with safe headers and a capture-independent boundary."""
        try:
            parts = []
            for part in multipart_parts(text, content_types):
                dispositions = part.get_all("Content-Disposition", [])
                if (
                    len(dispositions) != 1
                    or dispositions[0].defects
                    or part.get_content_disposition() != "form-data"
                ):
                    raise ValueError
                name = part.get_param("name", header="Content-Disposition")
                if not isinstance(name, str) or not name:
                    raise ValueError
                is_file = part.get_filename() is not None
                if is_file or part.is_multipart() or part.get_content_maintype() != "text":
                    self.counts["multipart files"] += 1
                    value = REDACTED
                elif is_secret_key(name):
                    self.counts["secret keys"] += 1
                    value = REDACTED
                else:
                    value = self.clean_text_body(part_text(part), part.get_content_type())
                clean_name = self.clean_identifiers(name)
                clean_name = "".join(char for char in clean_name if char.isprintable())
                clean_name = clean_name.replace("\\", "\\\\").replace('"', '\\"')
                filename = f'; filename="{REDACTED}"' if is_file else ""
                parts.append(
                    f'Content-Disposition: form-data; name="{clean_name}"{filename}\r\n\r\n{value}'
                )
        except (ValueError, LookupError, MessageError, RecursionError):
            self.counts["unparsed multipart bodies"] += 1
            return REDACTED, MULTIPART

        boundary = "sanitized-form-boundary"
        if any(f"--{boundary}" in part for part in parts):
            self.counts["unparsed multipart bodies"] += 1
            return REDACTED, MULTIPART
        body = "".join(f"--{boundary}\r\n{part}\r\n" for part in parts)
        return f"{body}--{boundary}--\r\n", f"{MULTIPART}; boundary={boundary}"


def multipart_parts(text: str, content_types: Iterable[str]) -> Iterable[EmailMessage]:
    for content_type in content_types:
        if "\r" in content_type or "\n" in content_type:
            continue
        message = BytesParser(policy=policy.default).parsebytes(
            f"Content-Type: {content_type}\r\n\r\n".encode() + text.encode()
        )
        if message.is_multipart() and not message.defects:
            return message.iter_parts()
    raise ValueError("invalid multipart body")


def part_text(part: EmailMessage) -> str:
    payload = part.get_payload(decode=True)
    if payload is None or part.defects:
        raise ValueError("invalid multipart payload")
    return payload.decode(part.get_content_charset() or "utf-8")


def plausible_cpr(match: re.Match[str]) -> bool:
    day, month = int(match.group(1)), int(match.group(2))
    return 1 <= day <= 31 and 1 <= month <= 12


def media_type(value: str) -> str:
    return value.partition(";")[0].strip().lower()


def json_scalar_type(value: Any) -> str:
    if isinstance(value, bool):
        return "bool"
    if value is None:
        return "null"
    if isinstance(value, (int, float)):
        return "number"
    return "string"


def drop_har_metadata(value: Any, counts: Counter[str], *, page: bool = False) -> Any:
    """Strip private HAR metadata before decoding any embedded application body."""
    if isinstance(value, dict):
        out = {}
        for key, item in value.items():
            if key.startswith("_") or key in HAR_PRIVATE_FIELDS or (page and key == "title"):
                counts["private HAR metadata fields"] += 1
            else:
                out[key] = drop_har_metadata(item, counts)
        return out
    if isinstance(value, list):
        return [drop_har_metadata(item, counts) for item in value]
    return value


def sanitize_har(
    har: dict[str, Any], pii_terms: Sequence[str] = ()
) -> tuple[dict[str, Any], Sanitizer]:
    sanitizer = Sanitizer(pii_terms)
    log = dict(har["log"])
    if "pages" in log:
        log["pages"] = [drop_har_metadata(page, sanitizer.counts, page=True) for page in log["pages"]]
    cleaned = drop_har_metadata({"log": log}, sanitizer.counts)
    clean_log = cleaned["log"]
    clean_log["entries"] = [sanitizer.sanitize_entry(entry) for entry in clean_log["entries"]]
    return scrub_pii_terms(cleaned, pii_terms, sanitizer.counts), sanitizer


# ---------------------------------------------------------------------------
# Caller-supplied personal terms
# ---------------------------------------------------------------------------

MIN_PII_TERM_LENGTH = 3


def pii_patterns(terms: Sequence[str]) -> list[tuple[re.Pattern[str], str]]:
    """Case-insensitive patterns for terms the heuristics cannot know (a surname, a school id).

    Longest terms first, so "Jane Doe" wins over "Doe". Each term gets a stable placeholder
    (`pii1`, `pii2`, ...) in the order given, so the output never reveals the term itself.
    """
    patterns: list[tuple[re.Pattern[str], str]] = []
    for index, term in enumerate(terms, start=1):
        stripped = term.strip()
        if len(stripped) < MIN_PII_TERM_LENGTH:
            raise HarToolError(
                f"--pii term #{index} is shorter than {MIN_PII_TERM_LENGTH} characters"
            )
        patterns.append((re.compile(re.escape(stripped), re.IGNORECASE), f"pii{index}"))
    patterns.sort(key=lambda item: len(item[0].pattern), reverse=True)
    return patterns


def scrub_terms(
    text: str, patterns: Iterable[tuple[re.Pattern[str], str]], counts: Counter[str]
) -> str:
    if text in REDACTED_TYPES:
        return text
    for pattern, placeholder in patterns:
        text, replaced = pattern.subn(placeholder, text)
        if replaced:
            counts["pii terms"] += replaced
    return text


def scrub_pii_terms(value: Any, terms: Sequence[str], counts: Counter[str]) -> Any:
    """Replace explicit terms in values (including hosts and other HAR metadata)."""
    patterns = pii_patterns(terms)
    if not patterns:
        return value

    def scrub(node: Any) -> Any:
        if isinstance(node, dict):
            return {key: scrub(item) for key, item in node.items()}
        if isinstance(node, list):
            return [scrub(item) for item in node]
        if isinstance(node, str):
            return scrub_terms(node, patterns, counts)
        return node

    return scrub(value)


# ---------------------------------------------------------------------------
# Verification
# ---------------------------------------------------------------------------


def verify_har(har: dict[str, Any], terms: Sequence[str] = ()) -> dict[str, Counter[str]]:
    """Report only finding counts and paths, masking unsafe keys in the paths themselves."""
    patterns = pii_patterns(terms)
    findings: dict[str, Counter[str]] = {}

    def record(path: str, counts: Counter[str]) -> None:
        if counts:
            findings.setdefault(path, Counter()).update(counts)

    def flag(path: str, category: str) -> None:
        record(path, Counter({category: 1}))

    def text_findings(text: str) -> Counter[str]:
        if text in REDACTED_TYPES:
            return Counter()
        counts: Counter[str] = Counter()
        # Check encoded form/URL components and HTML entities as well as literal text.
        for value in dict.fromkeys((text, decode_entities(unquote(text)))):
            matches = {
                "JWTs": sum(has_jwt_header(match) for match in JWT_RE.finditer(value)),
                "long token-like strings": sum(1 for _ in secret_spans(value)),
                "emails": sum(1 for _ in EMAIL_RE.finditer(value)),
                "CPR-like numbers": sum(plausible_cpr(match) for match in CPR_RE.finditer(value)),
                "PII terms": sum(sum(1 for _ in pattern.finditer(value)) for pattern, _ in patterns),
                "URL credentials": sum(1 for _ in USERINFO_RE.finditer(value)),
            }
            counts |= Counter({category: count for category, count in matches.items() if count})
        return counts

    def scan_body(text: str, mime_type: str, path: str) -> None:
        if not text or text in REDACTED_TYPES:
            return
        mime = media_type(mime_type)
        if mime == MULTIPART:
            record(path, text_findings(text))
            try:
                for index, part in enumerate(multipart_parts(text, [mime_type])):
                    part_path = f"{path}[{index}]"
                    name = part.get_param("name", header="Content-Disposition")
                    filename = part.get_filename()
                    if filename is not None and filename != REDACTED:
                        flag(part_path, "upload metadata")
                    if isinstance(name, str):
                        record(part_path, text_findings(name))
                    value = part_text(part)
                    if (filename is not None or (isinstance(name, str) and is_secret_key(name))) and not is_redacted(value):
                        flag(part_path, "unredacted form values")
                    scan_body(value, part.get_content_type(), part_path)
            except (ValueError, LookupError, MessageError, RecursionError):
                flag(path, "unverified multipart bodies")
            return
        if mime.endswith(("/json", "+json")) or text.lstrip().startswith(("{", "[")):
            try:
                decoded = json.loads(text)
            except (ValueError, RecursionError):
                if mime.endswith(("/json", "+json")):
                    flag(path, "unverified JSON bodies")
            else:
                walk(decoded, path, har_metadata=False)
                return
        stripped = text.strip()
        if mime == "application/x-www-form-urlencoded" or (
            not mime and FORM_BODY_RE.match(stripped)
        ):
            for index, (name, value) in enumerate(parse_qsl(stripped, keep_blank_values=True)):
                field_path = f"{path}[{index}]"
                record(field_path, text_findings(name))
                if is_secret_key(name) and not is_redacted(value):
                    flag(field_path, "unredacted form values")
                record(field_path, text_findings(value))
            return
        record(path, text_findings(text))
        embedded = Sanitizer()
        embedded.clean_embedded_secrets(text)
        record(path, embedded.counts)

    def scan_url(value: str, path: str) -> None:
        if value in REDACTED_TYPES:
            return
        try:
            url = urlsplit(value)
        except ValueError:
            flag(path, "unverified URLs")
            return
        if "@" in url.netloc:
            flag(path, "URL credentials")
        record(path, text_findings(url.netloc.rsplit("@", 1)[-1]))
        for segment in url.path.split("/"):
            record(path, text_findings(segment))
        for name, item in parse_qsl(url.query, keep_blank_values=True):
            record(path, text_findings(name))
            if is_secret_key(name) and not is_redacted(item):
                flag(path, "unredacted query values")
            record(path, text_findings(item))
        scan_body(url.fragment, "", path)

    def walk(
        node: Any, path: str, *, har_metadata: bool = True, page: bool = False, cookie: bool = False
    ) -> None:
        if isinstance(node, dict):
            for index, (key, value) in enumerate(node.items()):
                unsafe = text_findings(key)
                segment = f"[<key {index}>]" if unsafe else f"[{json.dumps(key)}]"
                child_path = path + segment
                record(child_path, unsafe)
                if har_metadata and (
                    key.startswith("_") or key in HAR_PRIVATE_FIELDS or (page and key == "title")
                ):
                    flag(child_path, "private HAR metadata fields")
                    continue
                name = node.get("name")
                named_value = key == "value" and isinstance(name, str)
                private = (
                    (cookie and key in {"name", "value"})
                    or (named_value and is_secret_key(name))
                    or (not har_metadata and (is_secret_key(key) or key == "comment"))
                )
                if private and not is_redacted(value):
                    flag(child_path, "unredacted private fields")
                is_url = key in {"url", "redirectURL"} or (named_value and name.lower() in URL_HEADERS)
                if har_metadata and is_url and isinstance(value, str):
                    scan_url(value, child_path)
                elif har_metadata and key == "text" and isinstance(value, str):
                    if node.get("encoding") == "base64" and value != REDACTED_BINARY:
                        flag(child_path, "unredacted binary bodies")
                    scan_body(value, str(node.get("mimeType", "")), child_path)
                elif har_metadata and key in {"pages", "cookies"} and isinstance(value, list):
                    for position, item in enumerate(value):
                        walk(item, f"{child_path}[{position}]", page=key == "pages", cookie=key == "cookies")
                else:
                    walk(value, child_path, har_metadata=har_metadata)
        elif isinstance(node, list):
            for index, item in enumerate(node):
                walk(item, f"{path}[{index}]", har_metadata=har_metadata)
        elif isinstance(node, str) or (isinstance(node, int) and not isinstance(node, bool)):
            record(path, text_findings(str(node)))

    walk(har, "$")
    return findings


# ---------------------------------------------------------------------------
# Inventory
# ---------------------------------------------------------------------------

DATE_SEGMENT_RE = re.compile(r"^\d{4}-\d{2}-\d{2}$")


def template_path(path: str) -> str:
    """Templates identifier segments: /lessons/42/x/2026-12-07 -> /lessons/{id}/x/{date}."""
    segments = []
    for segment in path.split("/"):
        if UUID_RE.match(segment) or (32 <= len(segment) <= 36 and HEX_CHARS.issuperset(segment)):
            segments.append("{uuid}")
        elif DATE_SEGMENT_RE.match(segment):
            segments.append("{date}")
        elif segment.isdecimal():
            segments.append("{id}")
        elif looks_secret_value(segment):
            segments.append("{secret}")
        else:
            segments.append(segment)
    return "/".join(segments)


def is_redacted(value: Any) -> bool:
    if isinstance(value, dict):
        return all(is_redacted(item) for item in value.values())
    if isinstance(value, list):
        return all(is_redacted(item) for item in value)
    return isinstance(value, str) and value in REDACTED_TYPES


def redacted_type(value: Any) -> str:
    if isinstance(value, dict):
        fields = []
        for key, item in value.items():
            kind = redacted_type(item)
            fields.append(key if kind == "string" else f"{key}:{kind}")
        return "object{" + ", ".join(sorted(fields)) + "}"
    if isinstance(value, list):
        return "array[" + ", ".join(redacted_type(item) for item in value) + "]"
    return REDACTED_TYPES[value]


def json_shape(value: Any, private: bool = False) -> Any:
    """Type skeleton of a JSON value, with original types for redacted leaves."""
    if (private or isinstance(value, str)) and is_redacted(value):
        return f"<redacted {redacted_type(value)}>"
    if isinstance(value, dict):
        return {
            key: json_shape(item, is_secret_key(key) or key == "comment")
            for key, item in value.items()
        }
    if isinstance(value, list):
        distinct = {}
        for item in value:
            shape = json_shape(item)
            distinct.setdefault(render_shape(shape), shape)
        return list(distinct.values())
    return json_scalar_type(value)


def render_shape(shape: Any) -> str:
    return json.dumps(shape, ensure_ascii=False, sort_keys=True)


def url_names_only(url: str) -> str:
    """URL with query values dropped (parameter names kept) and secret path segments hidden."""
    parts = urlsplit(url)
    segments = [
        "{secret}" if looks_secret_value(segment) else segment for segment in parts.path.split("/")
    ]
    names: list[str] = []
    for name, _value in parse_qsl(parts.query, keep_blank_values=True):
        if name not in names:
            names.append(name)
    query = "&".join(names)
    host = parts.netloc.rsplit("@", 1)[-1]
    return urlunsplit((parts.scheme, host, "/".join(segments), query, ""))


def response_content_type(entry: dict[str, Any]) -> str:
    content = entry.get("response", {}).get("content", {})
    mime = str(content.get("mimeType", "")).split(";")[0].strip()
    if mime:
        return mime
    for header in entry.get("response", {}).get("headers", []):
        if str(header.get("name", "")).lower() == "content-type":
            return str(header.get("value", "")).split(";")[0].strip()
    return "-"


def response_size(entry: dict[str, Any]) -> int:
    response = entry.get("response", {})
    content = response.get("content", {})
    size = content.get("size")
    if isinstance(size, int) and size >= 0:
        return size
    body = response.get("bodySize")
    return body if isinstance(body, int) and body >= 0 else 0


def parse_json_response(entry: dict[str, Any]) -> Any | None:
    content = entry.get("response", {}).get("content", {})
    if content.get("encoding") == "base64":
        return None
    text = content.get("text")
    if not isinstance(text, str):
        return None
    stripped = text.lstrip()
    if (
        not stripped.startswith(("{", "["))
        and not response_content_type(entry).lower().endswith(("/json", "+json"))
    ):
        return None
    try:
        return json.loads(text)
    except (json.JSONDecodeError, ValueError):
        return None


def build_inventory(har: dict[str, Any]) -> dict[str, Any]:
    entries = har.get("log", {}).get("entries", [])
    rows: dict[tuple[str, str, str, str, str], dict[str, int]] = {}
    shapes: dict[tuple[str, str], Counter[str]] = {}
    redirects: list[tuple[int, str, str]] = []

    for entry in entries:
        request = entry.get("request", {})
        response = entry.get("response", {})
        url = urlsplit(str(request.get("url", "")))
        method = str(request.get("method", "GET")).upper()
        host = url.netloc.rsplit("@", 1)[-1]
        tpath = template_path(url.path)
        status = int(response.get("status", 0))
        ctype = response_content_type(entry)
        row_key = (method, host, tpath, str(status), ctype)
        row = rows.setdefault(row_key, {"count": 0, "size": 0})
        row["count"] += 1
        row["size"] += response_size(entry)

        parsed = parse_json_response(entry)
        if parsed is not None:
            shape_key = (method, tpath)
            shapes.setdefault(shape_key, Counter())[render_shape(json_shape(parsed))] += 1

        location = ""
        for header in response.get("headers", []):
            if str(header.get("name", "")).lower() == "location":
                location = str(header.get("value", ""))
        if 300 <= status < 400 and location:
            redirects.append((status, str(request.get("url", "")), location))

    return {"rows": rows, "shapes": shapes, "redirects": redirects}


def render_redirect_chains(redirects: list[tuple[int, str, str]]) -> list[str]:
    """Groups hops into chains: each chain starts at a URL that is nobody's target."""
    targets = {target for _status, _source, target in redirects}
    hop_by_source: dict[str, tuple[int, str]] = {}
    for status, source, target in redirects:
        hop_by_source.setdefault(source, (status, target))

    lines: list[str] = []
    visited: set[str] = set()
    for _status, source, _target in redirects:
        if source in targets or source in visited:
            continue
        current = source
        chain = [url_names_only(current)]
        while current in hop_by_source and current not in visited:
            visited.add(current)
            status, target = hop_by_source[current]
            chain.append(f"--({status})--> {url_names_only(target)}")
            current = target
        lines.append("1. " + "\n   ".join(chain))
    # Any hops not part of a walked chain (loops) are listed individually.
    for status, source, target in redirects:
        if source not in visited:
            visited.add(source)
            lines.append(
                f"1. {url_names_only(source)} --({status})--> {url_names_only(target)} (unlinked hop)"
            )
    return lines


def render_inventory(inventory: dict[str, Any]) -> str:
    lines: list[str] = []
    lines.append("## Endpoint inventory")
    lines.append("")
    lines.append("| Method | Host | Path | Status | Content-Type | Requests | Size (bytes) |")
    lines.append("| --- | --- | --- | --- | --- | --- | --- |")
    for (method, host, tpath, status, ctype), row in inventory["rows"].items():
        lines.append(
            f"| {method} | {host} | `{tpath}` | {status} | {ctype} | {row['count']} | {row['size']} |"
        )
    lines.append("")
    lines.append("## Response JSON shapes (types only)")
    lines.append("")
    if not inventory["shapes"]:
        lines.append("_No JSON responses captured._")
    for (method, tpath), counter in sorted(inventory["shapes"].items()):
        lines.append(f"### `{method} {tpath}`")
        lines.append("")
        for shape, count in sorted(counter.items(), key=lambda item: (-item[1], item[0])):
            lines.append(f"```json")
            lines.append(shape)
            lines.append("```")
            lines.append(f"{count} response(s) with this shape.")
            lines.append("")
    lines.append("## Redirect chain")
    lines.append("")
    chains = render_redirect_chains(inventory["redirects"])
    if not chains:
        lines.append("_No redirects captured._")
    else:
        lines.append("Locations shown with query parameter names only (values dropped).")
        lines.append("")
        lines.extend(chains)
    lines.append("")
    return "\n".join(lines)


# ---------------------------------------------------------------------------
# Fixture extraction
# ---------------------------------------------------------------------------


def anonymize_json(
    value: Any, key: str | None, sanitizer: Sanitizer, path: str = "$"
) -> Any:
    """Fixture anonymisation with stable joins and no original free-text strings."""
    if isinstance(value, dict):
        out: dict[str, Any] = {}
        for child_key, child in value.items():
            normalized = _normalized_key(str(child_key))
            child_path = f"{path}.{child_key}"
            # These Studica fields trip the generic `code`/`session` secret heuristic. They are
            # schedule/profile data, not credentials, and need specialised fixture handling.
            fixture_special = normalized in {
                "schoolcode",
                "sessionid",
                "sessionentitytype",
                "sessionnorm",
            }
            if is_secret_key(str(child_key)) and not fixture_special:
                sanitizer.counts["secret keys"] += 1
                out[child_key] = REDACTED
            else:
                out[child_key] = anonymize_json(child, str(child_key), sanitizer, child_path)
        return out
    if isinstance(value, list):
        return [
            anonymize_json(item, key, sanitizer, f"{path}[{index}]")
            for index, item in enumerate(value)
        ]
    if isinstance(value, bool) or value is None:
        return value
    if isinstance(value, (int, float)):
        if key is not None and any(word in ID_KEY_WORDS for word in key_words(key)):
            sanitizer.counts["ids hashed"] += 1
            return int(sanitizer.pseudo.hashed_id(str(int(value))))
        if isinstance(value, float):
            # Fractional measures (file sizes in MB, durations) keep their JSON type but lose
            # raw digit runs: long decimal expansions can look like personal-number sequences
            # to scanners, and no fixture needs more than sub-percent precision.
            sanitizer.counts["numbers rounded"] += 1
            return round(value, 4)
        return value
    return anonymize_string(str(value), key, sanitizer, path)


def neutral_text(value: str) -> str:
    """Same-length neutral prose; empty values remain empty."""
    if not value:
        return value
    repetitions = len(value) // len(LOREM) + 1
    return (LOREM * repetitions)[: len(value)]


def _redacted_id(path: str, prefix: str = "id") -> str:
    digest = hashlib.sha256(f"redacted-{prefix}|{path}".encode("utf-8")).hexdigest()[:16]
    return f"{prefix}-{digest}"


def anonymize_string(
    value: str, key: str | None, sanitizer: Sanitizer, path: str = "$"
) -> str:
    normalized = _normalized_key(key or "")
    if value in REDACTED_TYPES:
        value = REDACTED
    if normalized == "schoolcode":
        return "<school-code>" if value else value
    if normalized == "schoolname":
        return "School Example" if value else value
    if normalized == "sessionentitytype":
        return "Session" if value else value
    if normalized == "sessionnorm":
        return "Normal" if value else value
    if normalized == "sessionid" and value == REDACTED:
        sanitizer.counts["redacted ids replaced"] += 1
        return _redacted_id(path, "session")
    if looks_secret_value(value):
        sanitizer.counts["secret-shaped values"] += 1
        return REDACTED
    if key is not None:
        words = key_words(key)
        if any(word in ID_KEY_WORDS for word in words):
            sanitizer.counts["ids hashed"] += 1
            if value == REDACTED:
                return _redacted_id(path)
            return sanitizer.pseudo.hashed_id(value)
        if normalized in {"title", "customtitle"} or (
            "subjectcourses" in path.lower() and normalized in {"name", "designation"}
        ):
            sanitizer.counts["subjects replaced"] += 1
            return sanitizer.pseudo.subject(value) if value else value
        if normalized in FREE_TEXT_KEYS:
            sanitizer.counts["free text replaced"] += 1
            return neutral_text(value)
        if normalized == "phonenumber":
            return "0" * len(value)
        if any(word in EMAIL_KEY_WORDS for word in words):
            if EMAIL_RE.fullmatch(value.strip()):
                sanitizer.counts["emails"] += 1
                local = f"{sanitizer.pseudo.first_name(value)}.{sanitizer.pseudo.last_name(value)}".lower()
                return f"{local}@example.invalid"
        if normalized in {"createdby", "basedataupdatedby"} and INITIALS_RE.match(value):
            return sanitizer.pseudo.initials(value)
        if any(word in NAME_KEY_WORDS for word in words):
            sanitizer.counts["names"] += 1
            return sanitizer.pseudo.name_value(value)
        if normalized == "designation" and not looks_like_room(value):
            sanitizer.counts["designations replaced"] += 1
            digest = hashlib.sha256(f"designation|{value}".encode("utf-8")).hexdigest()[:6]
            return f"Room {digest}"
        if normalized in ENUM_VALUE_KEYS:
            return "Unknown" if value == REDACTED else value
    if looks_like_room(value):
        sanitizer.counts["rooms kept"] += 1
        return value
    if looks_like_date(value):
        sanitizer.counts["dates shifted"] += 1
        return shift_date_string(value)
    if ISO_TIME_RE.match(value):
        return value
    if UUID_RE.match(value):
        sanitizer.counts["ids hashed"] += 1
        return sanitizer.pseudo.hashed_id(value)
    sanitizer.counts["free text replaced"] += 1
    return neutral_text(value)


def trim_response_records(value: Any, maximum: int | None) -> Any:
    """Trim record arrays, retaining SessionPlan course/programme joins."""
    if maximum is None:
        return value
    if maximum < 1:
        raise HarToolError("--max-records must be at least 1")
    if isinstance(value, list):
        return value[:maximum]
    if not isinstance(value, dict):
        return value
    if isinstance(value.get("sessions"), list):
        out = dict(value)
        sessions = out["sessions"][:maximum]
        out["sessions"] = sessions
        course_ids = {
            course_id
            for session in sessions
            for course_id in session.get("subjectCourseIds", [])
        }
        programme_ids = {
            programme_id
            for session in sessions
            for programme_id in session.get("educationalProgrammeIds", [])
        }
        courses = [
            course for course in out.get("subjectCourses", []) if course.get("id") in course_ids
        ][:maximum]
        programme_ids.update(
            course.get("defaultEducationalProgrammeId") for course in courses
        )
        out["subjectCourses"] = courses
        out["educationalProgrammes"] = [
            programme
            for programme in out.get("educationalProgrammes", [])
            if programme.get("id") in programme_ids
        ][:maximum]
        return out
    out = dict(value)
    for key in ("matchedGroups", "unmatchedParentGroups"):
        if isinstance(out.get(key), list):
            out[key] = out[key][:maximum]
    return out


def collect_identifier_values(value: Any) -> set[str]:
    """Collect already-anonymised values under id-like keys from a related fixture."""
    found: set[str] = set()

    def walk(node: Any, key: str | None = None) -> None:
        if isinstance(node, dict):
            for child_key, child in node.items():
                walk(child, str(child_key))
        elif isinstance(node, list):
            for child in node:
                walk(child, key)
        elif key is not None and any(word in ID_KEY_WORDS for word in key_words(key)):
            if isinstance(node, (str, int)) and not isinstance(node, bool):
                found.add(str(node))

    walk(value)
    return found


def filter_related_records(value: Any, related_ids: set[str]) -> Any:
    """Keep top-level lookup rows whose primary id occurs in a related fixture."""
    if not related_ids or not isinstance(value, list):
        return value
    identifying_keys = {"id", "schoolhourentryid", "journalid", "calendareventid"}
    return [
        item
        for item in value
        if isinstance(item, dict)
        and any(
            _normalized_key(str(key)) in identifying_keys and str(item_value) in related_ids
            for key, item_value in item.items()
        )
    ]


# ---------------------------------------------------------------------------
# Output safety
# ---------------------------------------------------------------------------


def is_inside_git_worktree(path: Path) -> bool:
    current = path.resolve()
    directory = current if current.is_dir() else current.parent
    while True:
        if (directory / ".git").exists():
            return True
        if directory.parent == directory:
            return False
        directory = directory.parent


def check_output_path(path: Path, allow_repo: bool) -> None:
    if not allow_repo and is_inside_git_worktree(path):
        raise HarToolError(
            f"refusing to write {path} inside a git working tree; "
            "HAR files belong outside the repository. "
            "Save elsewhere, or pass --allow-repo if you really mean it."
        )


# ---------------------------------------------------------------------------
# HAR I/O
# ---------------------------------------------------------------------------


def load_har(path: Path) -> dict[str, Any]:
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except FileNotFoundError as error:
        raise HarToolError(f"cannot read {path}: no such file") from error
    except OSError as error:
        raise HarToolError(f"cannot read {path}: {error}") from error
    except (json.JSONDecodeError, ValueError) as error:
        raise HarToolError(f"{path} is not valid JSON: {error}") from error
    if (
        not isinstance(data, dict)
        or not isinstance(data.get("log"), dict)
        or not isinstance(data["log"].get("entries"), list)
    ):
        raise HarToolError(f"{path} is not a HAR file (missing log.entries)")
    return data


def entries_of(har: dict[str, Any]) -> list[dict[str, Any]]:
    return list(har.get("log", {}).get("entries", []))


# ---------------------------------------------------------------------------
# Commands
# ---------------------------------------------------------------------------


def cmd_sanitize(args: argparse.Namespace) -> int:
    check_output_path(args.output, args.allow_repo)
    har = load_har(args.input)
    sanitized, sanitizer = sanitize_har(har, args.pii)
    args.output.write_text(json.dumps(sanitized, ensure_ascii=False, indent=2), encoding="utf-8")
    print(f"sanitized {len(entries_of(sanitized))} entries -> {args.output}")
    print("redacted (counts only, never values):")
    for category, count in sorted(sanitizer.counts.items()):
        print(f"  {category}: {count}")
    return 0


def cmd_verify(args: argparse.Namespace) -> int:
    try:
        findings = verify_har(load_har(args.input), args.pii)
    except (HarToolError, ValueError, RecursionError):
        print("verification errors: 1", file=sys.stderr)
        return 2
    total = sum(sum(counts.values()) for counts in findings.values())
    print(f"findings: {total}")
    for path, counts in sorted(findings.items()):
        for category, count in sorted(counts.items()):
            print(f"  {path}: {category}: {count}")
    return int(bool(findings))


def cmd_inventory(args: argparse.Namespace) -> int:
    har = load_har(args.input)
    print(render_inventory(build_inventory(har)))
    return 0


def cmd_fixture(args: argparse.Namespace) -> int:
    check_output_path(args.output, args.allow_repo)
    har = load_har(args.input)
    try:
        pattern = re.compile(args.match)
    except re.error as error:
        raise HarToolError(f"--match is not a valid regex: {error}") from error

    candidates = [
        entry
        for entry in entries_of(har)
        if pattern.search(urlsplit(str(entry.get("request", {}).get("url", ""))).path)
    ]
    if not candidates:
        available = sorted(
            {
                urlsplit(str(entry.get("request", {}).get("url", ""))).path
                for entry in entries_of(har)
            }
        )
        preview = "\n  ".join(available[:20])
        raise HarToolError(f"no request path matches {args.match!r}; captured paths:\n  {preview}")
    index = getattr(args, "index", 0)
    all_matching = getattr(args, "all_matching", False)
    if not all_matching and (index < 0 or index >= len(candidates)):
        raise HarToolError(
            f"--index {index} is out of range for {len(candidates)} matching request(s)"
        )
    selected = candidates if all_matching else [candidates[index]]
    if len(candidates) > 1:
        selection = "all matching responses" if all_matching else f"index {index}"
        print(
            f"note: {len(candidates)} requests match {args.match!r}; using {selection}",
            file=sys.stderr,
        )

    bodies = []
    for entry in selected:
        content = entry.get("response", {}).get("content", {})
        if content.get("encoding") == "base64":
            raise HarToolError("matched response is binary; pick a JSON endpoint")
        text = content.get("text")
        if not isinstance(text, str):
            raise HarToolError("matched response has no captured body (content.text missing)")
        try:
            bodies.append(json.loads(text))
        except (json.JSONDecodeError, ValueError) as error:
            raise HarToolError(f"matched response body is not JSON: {error}") from error
    if all_matching:
        if any(not isinstance(body, list) for body in bodies):
            raise HarToolError("--all-matching requires JSON array responses")
        data = [item for body in bodies for item in body]
    else:
        data = bodies[0]

    sanitizer = Sanitizer()
    anonymized = scrub_pii_terms(anonymize_json(data, None, sanitizer), args.pii, sanitizer.counts)
    related_ids: set[str] = set()
    for related_path in getattr(args, "related_to", []):
        try:
            related = json.loads(related_path.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError, ValueError) as error:
            raise HarToolError(f"cannot read related fixture {related_path}: {error}") from error
        related_ids.update(collect_identifier_values(related))
    anonymized = filter_related_records(anonymized, related_ids)
    anonymized = trim_response_records(anonymized, getattr(args, "max_records", None))
    args.output.write_text(
        json.dumps(anonymized, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    print(f"fixture written -> {args.output}")
    print("anonymised (counts only, never values):")
    for category, count in sorted(sanitizer.counts.items()):
        print(f"  {category}: {count}")
    return 0


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="har_tool",
        description="Sanitise, inventory and fixture-ise HAR captures of the Studica API.",
    )
    subcommands = parser.add_subparsers(dest="command", required=True)

    sanitize = subcommands.add_parser(
        "sanitize",
        help="redact secrets/personal data from a HAR, keeping its structure",
        description=(
            "Redacts cookies, Set-Cookie, Authorization, secret-looking keys, JWT-shaped and "
            "long base64/hex values, emails and CPR-like numbers. Names receive stable "
            "pseudonyms. Structure, URLs (with credentials removed), methods, statuses, "
            "timings and content types are kept. Prints redaction counts, never values."
        ),
    )
    sanitize.add_argument("input", metavar="IN.har", type=Path, help="raw HAR capture")
    sanitize.add_argument("output", metavar="OUT.har", type=Path, help="sanitised output HAR")
    sanitize.add_argument(
        "--allow-repo",
        action="store_true",
        help="allow writing OUT.har inside a git working tree (default: refuse)",
    )
    sanitize.add_argument(
        "--pii",
        action="append",
        default=[],
        metavar="TERM",
        help=(
            "a personal term the heuristics cannot know (your surname, your school's domain "
            "label); replaced everywhere, hostnames included, case-insensitively; repeatable"
        ),
    )
    sanitize.set_defaults(func=cmd_sanitize)

    verify = subcommands.add_parser(
        "verify",
        help="check a sanitised HAR for residual secrets and personal data",
        description="Prints only finding counts and key paths. Exits non-zero on findings or errors.",
    )
    verify.add_argument("input", metavar="IN.har", type=Path, help="sanitised HAR")
    verify.add_argument(
        "--pii", action="append", default=[], metavar="TERM",
        help="same personal term supplied to sanitize; repeatable",
    )
    verify.set_defaults(func=cmd_verify)

    inventory = subcommands.add_parser(
        "inventory",
        help="markdown endpoint table, JSON shape skeletons and redirect chain",
        description=(
            "Prints markdown for docs/research/STUDICA_API.md: a request table with id-like "
            "path segments templated ({id}/{uuid}/{date}), de-duplicated JSON response "
            "key-shape skeletons with redacted types, and the redirect chain with query parameter "
            "names only."
        ),
    )
    inventory.add_argument("input", metavar="IN.har", type=Path, help="HAR capture")
    inventory.set_defaults(func=cmd_inventory)

    fixture = subcommands.add_parser(
        "fixture",
        help="extract one anonymised JSON response body for fixtures/",
        description=(
            "Extracts one JSON response whose request path matches PATH_REGEX and writes it "
            "anonymised: free text -> neutral placeholders, titles -> fake subjects, names -> "
            "fake Danish names, room codes kept, dates shifted, ids hashed consistently, "
            "secrets redacted. --index selects among repeated captures; --max-records trims "
            "record arrays while keeping SessionPlan joins; --related-to filters lookup rows."
        ),
    )
    fixture.add_argument("input", metavar="IN.har", type=Path, help="sanitised HAR")
    fixture.add_argument(
        "--match", required=True, metavar="PATH_REGEX", help="regex matched against the request path"
    )
    fixture.add_argument("output", metavar="OUT.json", type=Path, help="fixture file to write")
    fixture.add_argument(
        "--index",
        type=int,
        default=0,
        metavar="N",
        help="zero-based matching response to extract (default: 0)",
    )
    fixture.add_argument(
        "--all-matching",
        action="store_true",
        help="combine every matching JSON array response before filtering and trimming",
    )
    fixture.add_argument(
        "--max-records",
        type=int,
        metavar="N",
        help="trim response record arrays to at most N rows, retaining SessionPlan joins",
    )
    fixture.add_argument(
        "--related-to",
        action="append",
        default=[],
        type=Path,
        metavar="FIXTURE.json",
        help=(
            "keep only lookup rows whose id occurs in this anonymised fixture; repeatable"
        ),
    )
    fixture.add_argument(
        "--allow-repo",
        action="store_true",
        help="allow writing OUT.json inside a git working tree (default: refuse)",
    )
    fixture.add_argument(
        "--pii",
        action="append",
        default=[],
        metavar="TERM",
        help=(
            "a personal term the heuristics cannot know (your surname, your school's domain "
            "label); replaced everywhere, hostnames included, case-insensitively; repeatable"
        ),
    )
    fixture.set_defaults(func=cmd_fixture)

    return parser


def main(argv: Sequence[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    try:
        return int(args.func(args))
    except HarToolError as error:
        print(f"error: {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
