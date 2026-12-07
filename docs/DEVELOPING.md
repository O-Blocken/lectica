# Local development with `fake-studica`

`tools/fake-studica` is a standalone loopback server that reproduces the full Studica login chain and schedule API offline. It lets contributors develop and test the real authentication and schedule-sync stack end to end without a Danish school account and without ever sending requests to live KMD, Unilogin, NemLog-in, MitID, or Studica servers.

## Quick start

### Plain HTTP (default)

```bash
cargo run -p fake-studica -- --port 8080
```

### Self-signed HTTPS (multi-host)

`mitid-auth`'s `StudicaLogin` validates `https://` URLs and the real service hostnames (`identity.kmd.dk`, `idpproxy.identity.kmd.dk`, `broker.unilogin.dk`, `login.nemlog-in.dk`, `nemlog-in.mitid.dk`, `www.mitid.dk`, `app.studica.dk`). Start the server with `--tls` to generate an ephemeral self-signed certificate covering all of those hostnames plus `localhost` and `127.0.0.1`:

```bash
cargo run -p fake-studica -- --tls --port 8443 --cert-out /tmp/fake-studica.pem
```

You can also run both plain HTTP and self-signed HTTPS against the same in-memory state:

```bash
cargo run -p fake-studica -- --port 8080 --tls-port 8443 --cert-out /tmp/fake-studica.pem
```

### CLI options

| Flag | Default | Purpose |
| --- | --- | --- |
| `--port <PORT>` | `8080` | Primary loopback port (`127.0.0.1`). |
| `--tls` | off | Serve self-signed HTTPS on the primary port instead of plain HTTP. |
| `--tls-port <PORT>` | off | Bind a second self-signed HTTPS listener sharing the same state. |
| `--cert-out <PATH>` | off | Write the generated self-signed PEM certificate to `PATH`. |
| `--approve-after <SECS>` | `2` | Automatically advance MitID app polling from TQR -> `channel_verified` -> `OK` after `SECS` seconds (`0` advances one stage per poll). |
| `--manual` | off | Hold MitID app polling at TQR until you approve or reject manually. |
| `--current-week` | off | Shift the anonymised schedule fixture dates so the first lesson falls on today's date. |
| `--bot-check` | off | Start with the STIL `security-check.stil.dk` redirect armed. |

## Simulating approval, schedule changes, and errors

While `fake-studica` is running, you can control it either from the terminal (type a key and press Enter) or over HTTP:

| Terminal key | HTTP endpoint | Effect |
| --- | --- | --- |
| `a` | `POST /_fake/approve` | Approve the latest pending MitID app challenge (`?ticket=...` optional). |
| `r` | `POST /_fake/reject` | Reject the latest pending challenge (`?kind=reject\|cancel\|expire`). |
| `c` | `POST /_fake/mutate?kind=cancel` | Cancel the first active lesson in the session plan. |
| `m` | `POST /_fake/mutate?kind=room` | Move the first lesson to an alternate room (`Room B204`). |
| `t` | `POST /_fake/mutate?kind=time` | Shift the start/end time of a lesson. |
| `+` | `POST /_fake/mutate?kind=add` | Append a new synthetic lesson to the session plan. |
| `b` | `POST /_fake/bot-check` | Toggle (or set with `?enabled=true\|false`) a 302 redirect to `https://security-check.stil.dk/challenge`. |
| `x` | `POST /_fake/expire-tokens?refresh=true` | Invalidate active access tokens (and refresh tokens when `refresh=true`) to trigger `401` and `invalid_grant`. |
| `q` | — | Shut down cleanly. |

## What `fake-studica` covers

1. **KMD OAuth2 (`identity.kmd.dk`)**
   - `GET /adfs/oauth2/authorize/`: validates `response_type=code` and `code_challenge_method=S256`, redirects `domain_hint` -> `RedirectToIdentityProvider`, then hands off to KMD SAML `idpproxy`.
   - `POST /adfs/oauth2/token/`: verifies single-use authorization codes and PKCE S256 `code_verifier`, issues access + refresh tokens, rotates refresh tokens on `grant_type=refresh_token`, and returns HTTP 400 `{"error":"invalid_grant"}` on expired, unknown, or replayed codes/refresh tokens.
2. **SAML, Unilogin broker, and NemLog-in hops**
   - Reproduces the full 28-hop sequence documented in [`docs/research/MITID_PROTOCOL.md`](research/MITID_PROTOCOL.md): KMD `idpproxy`, Unilogin IdP selection (`selectedIdp=nemlogin3`), NemLog-in SAML 307/302 hand-off, `/login/mitid` verification token + inline JS `uuid`/`challenge`, `/login/mitid/initialize` returning a base64 `Aux` payload (with distinct bootstrapper vs. core-client checksums), and the return SAML auto-submit forms ending in `302` to the requested `redirect_uri` with `code` and `state`.
3. **MitID core, code-app, and cryptographic verification (`www.mitid.dk`)**
   - Session load (`GET`), user identification (`PUT`; rejects empty or `"unknown"` with `control.identity_not_found`), `/next`, `init-auth`, and long-polling `/mitid-code-app-state-notifier/poll` (`channel_validation_tqr` -> `channel_verified` -> `OK` with `payload.response` and `payload.responseSignature`, plus `timeout` while waiting).
   - Real server-side 4096-bit MitID SRP-6a (`init`), constant-time verification of `m1` and the `flowValueProof` HMAC (`prove`), AES-256-GCM (16-byte IV) decryption and verification of `encAuth` against `responseSignature` (`verify`), and finalization (`PUT .../finalization` returning `authorizationCode`). Reuses `mitid-auth`'s public modulus and crypto helpers.
4. **Studica API (`app.studica.dk`)**
   - Serves `AvailableSchools`, `AuthorizationClaims`, `StudentProfileForStudent`, `SessionPlan` (with `startDate`/`endDate` filtering), `EmployeeNames`, `MultipleSchoolHourEntryStartAndEndTimes`, and `RoomDesignations` directly from the anonymised JSON in [`fixtures/`](../fixtures/), requiring a valid `Authorization: Bearer <access_token>` header.

## Wire-shape notes

Sanitised captures sometimes replace redacted JSON objects with plain strings. Where `docs/research/MITID_PROTOCOL.md` notes a string shape from a sanitised capture that disagrees with the public reference clients (`MitID-BrowserClient`, `aula`, `mitid-cli`, `mitid_connect`) and `crates/mitid-auth/src/api.rs`, `fake-studica` follows the reference clients:

- `POST .../init` returns `"srpSalt": {"value": "<hex>"}` (wrapped object, not a bare string).
- `POST .../prove` expects `"flowValueProof": {"value": "<hex>"}` (wrapped object, matching `mitid-auth`).
- `riskdata` is optional on `init-auth`, `init`, `prove`, and `verify`, matching clients that omit empty `riskdata` arrays.

## Running the end-to-end tests

```bash
cargo test -p fake-studica
```

The integration suite in `tools/fake-studica/tests/end_to_end.rs` drives `mitid_auth::StudicaLogin` (with the real `ReqwestTransport`), `studica_api::auth::OAuthClient`, `studica_api::StudicaClient`, and `studica_core::StudicaSource` against live loopback instances of `fake-studica`, covering the full login flow, PKCE rejection, refresh rotation, schedule diffing on `/_fake/mutate`, manual `/_fake/approve` and `/_fake/reject`, token expiry, and STIL bot-check redirects.
