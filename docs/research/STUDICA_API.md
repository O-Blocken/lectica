# Studica API research notes

This file will include the results of exploring the Studica endpoints.

> **Status: UNMAPPED.** The Studica API (`app.studica.dk`, by KMD) is undocumented and has not
> been captured yet. Nothing in the codebase names a Studica endpoint; `crates/studica-api`
> contains only the request plumbing (`StudicaClient`, `Session`, `ApiError`) and a test-only
> double. This file becomes the endpoint map as soon as the live capture below lands.

## What is unknown (and why we capture)

| Question | Why it matters | Where it is raised |
| --- | --- | --- |
| Cookie session, bearer token, or both? | `Session` supports either; the client sends both when present | this file |
| Session lifetime / refresh: is there a refresh token, or is MitID re-auth forced? | Poller pause/resume policy | `docs/IDEA.md` (Open Questions: Token Lifespan & Refresh) |
| Does the Studica -> Unilogin -> MitID chain differ per school (e.g. Microsoft Entra ID)? | Login flow support | `docs/IDEA.md` (School-Specific Variations) |
| Endpoint paths, query/body parameter names, JSON shapes | Everything in `crates/studica-api/src/models/` | this file |
| KMD schema drift (unversioned internal JSON) | Defensive deserialization and fixture tests | `docs/IDEA.md` (KMD Schema Drift) |

The MitID/Unilogin side of the login is protocol work, not API work: follow the live-capture
checklist in [`MITID_PROTOCOL.md`](MITID_PROTOCOL.md) (sections A-D, items 1-21) for the
redirect chain, `aux` extraction, SRP/finalization and the STIL bot challenge. This file only
covers the Studica API surface (authenticated XHR/fetch traffic) and how to handle the capture.

## Live capture procedure (for the human)

Capture **two** HAR files. Save them **outside the repository**, e.g.
`%LOCALAPPDATA%\lectica-capture\` on Windows or `~/.cache/lectica-capture/` on Linux and macOS.
Raw HARs contain session tokens and personal data and must never be committed or pasted
anywhere (`scripts/har_tool.py` refuses to write inside a git working tree for this reason).

### Browser setup (Chrome or Edge)

1. Start logged out: log out of Studica (if logged in) and clear cookies for `app.studica.dk`
   so the capture starts from a clean state.
2. DevTools -> **Network** tab: enable **Preserve log** and **Disable cache**.
3. Keep throttling at "No throttling" - we want realistic timing values.

### Capture A: the full login

4. From the logged-out state, record the whole chain: Studica login -> Unilogin -> MitID
   (approve in the MitID app) -> back to the Studica dashboard.
5. Also capture one **cancellation/expiry** if safe (cancel in the MitID app), so failure
   statuses are visible too.
6. Answer the login-side checklist items in
   [`MITID_PROTOCOL.md`](MITID_PROTOCOL.md) from the same capture (redirect chain, cookie
   **names** per hop, `aux`, PKCE fields, code exchange, final Studica session cookie/token).
   Record names, types and lengths only - never live values.

### Capture B: the API surface

7. With the fresh session, browse and record:
   - schedule for **this week**;
   - schedule for **next week** (a second window exercises date/week parameters);
   - one **lesson detail** that has a note and homework;
   - **assignments** (list and, if cheap, one detail);
   - **absence** overview.
8. Take note of the **session lifetime**: after the capture, keep the tab open and watch when
   requests start failing (401, redirect to login, or an HTML page where JSON was expected).
   Record roughly how long the session lasted and whether anything refreshed it silently.
9. Save both HARs in the outside-repo directory from step 0.

### From capture to artifacts

All commands run from the repository root (Python 3.11+, standard library only):

```bash
# 1. Redact secrets and personal data (cookies, Authorization, tokens, JWT-shaped values,
#    names, emails, CPR-like numbers -> stable pseudonyms). Prints counts only.
python -I scripts/har_tool.py sanitize HAR/login.har HAR/login-sanitized.har
python -I scripts/har_tool.py sanitize HAR/browse.har HAR/browse-sanitized.har

# 2. Endpoint inventory -> paste the markdown output straight into the table below.
python -I scripts/har_tool.py inventory HAR/login-sanitized.har
python -I scripts/har_tool.py inventory HAR/browse-sanitized.har

# 3. Extract anonymised response bodies for fixtures/ (from the SANITISED capture):
python -I scripts/har_tool.py fixture HAR/browse-sanitized.har \
    --match 'schedule' --allow-repo fixtures/schedule-current-week.json
```

`HAR/` above stands for the outside-repo capture directory from step 0.

What the tool does and does not do:

- **`sanitize`** keeps structure - URLs with secret params blanked, methods, statuses, timings,
  content types - and replaces cookie/Set-Cookie/Authorization values, secret-looking keys and
  values (tokens, codes, state/nonce/csrf/verifier/challenge, JWT-shaped and long base64/hex
  strings), names, emails and CPR-like numbers. Binary bodies are replaced wholesale. The
  summary it prints contains counts only, never values. Review the output once before sharing.
- **`inventory`** prints the request table (ids templated as `{id}`/`{uuid}`/`{date}`),
  de-duplicated JSON key-shape skeletons (types only) and the redirect chain with query
  parameter names only. Safe to paste here.
- **`fixture`** extracts one JSON response body and anonymises it for `fixtures/`
  (see [`../fixtures/README.md`](../fixtures/README.md)). It refuses to write inside a git
  working tree unless `--allow-repo` is passed - pass it only for this final, anonymised output.

Pseudonyms and hashed ids are deterministic, so the same name or id maps to the same fake
across runs and files - structure stays testable, values stay private.

## Endpoint table (to fill from `inventory` output)

Paste the inventory table here, then add columns by hand as the semantics become clear.
Do not invent rows.

| Method | Host | Path | Status | Content-Type | Params (names, types) | Meaning | Model (planned) |
| --- | --- | --- | --- | --- | --- | --- | --- |
| _e.g. GET_ | _app.studica.dk_ | `/api/schedule/{date}` | 200 | application/json | `week: int` | _what the caller sees_ | `models::schedule` |

## Response JSON shapes (to fill)

Paste the per-endpoint skeletons from the `inventory` output into fenced code blocks here, then
annotate which fields map to `studica-core`'s `Lesson`/`ScheduleEvent` model. Remember
`#[serde(default)]` on every volatile field when the DTOs land in `crates/studica-api/src/models/`.

## Session and auth mapping (to fill)

| Question | Answer from the capture |
| --- | --- |
| Auth mechanism (cookie / bearer / both) | |
| Cookie names sent to `app.studica.dk` | |
| Token location (cookie value / `Authorization` header / body field) | |
| Session lifetime observed | |
| Refresh behavior (silent refresh token? forced MitID re-auth?) | |
| 401 vs redirect-to-login behavior on expiry | |
| CSRF/state requirements on mutating requests | |

## Definition of done for this file

- [ ] Two sanitized captures exist outside the repository.
- [ ] Endpoint table filled from `inventory` output (login + browse captures).
- [ ] Response shapes annotated; DTO plan agreed before implementing `models/`.
- [ ] Session/auth mapping table filled.
- [ ] Fixtures extracted for at least: schedule (two windows), assignments, absence.
- [ ] `docs/ARCHITECTURE.md` updated as the new `models/` modules land.