# MitID app-login protocol research

## Scope and verification status

This document describes the protocol core implemented in `crates/mitid-auth/`: generic broker parameters, MitID app authentication, SRP-6a, QR/code-app channel binding, and final authorization-code retrieval. It does **not** describe a verified Studica or Unilogin login chain.

No live MitID, Studica, or Unilogin requests were made for this work. “Verified” below means checked against public source and offline golden vectors, not against the current production service. All inspected implementations are MIT-licensed; the Rust implementation was written from the protocol behavior rather than copied wholesale.[1][3][5]

## Sources and licences

| Citation | Project and inspected revision | Licence / relevant material |
| --- | --- | --- |
| [1] | [Hundter/MitID-BrowserClient](https://github.com/Hundter/MitID-BrowserClient), commit [`1cf222929c169e5b1962a6d21bb5fef264c8fe4f`](https://github.com/Hundter/MitID-BrowserClient/tree/1cf222929c169e5b1962a6d21bb5fef264c8fe4f) | MIT, copyright 2024 Hundter. `BrowserClient/BrowserClient.py`, `BrowserClient/CustomSRP.py`, `BrowserClient/Helpers.py`: core requests, app polling, SRP, QR payloads. |
| [2] | [Saturate/mitid-cli](https://github.com/Saturate/mitid-cli), commit [`307dca556a04987d3482cf06f09d7d5d964cce58`](https://github.com/Saturate/mitid-cli/tree/307dca556a04987d3482cf06f09d7d5d964cce58) | MIT, copyright 2024 Saturate. `src/client.ts`, `src/srp.ts`, `test/srp.test.ts`: independent TypeScript port and Python-derived golden vectors; its documented focus is the test environment. |
| [3] | [HairingX/mitid_connect](https://github.com/HairingX/mitid_connect), commit [`a15efdb68e2fa471b15bf3f5bc97f3545a83fb6b`](https://github.com/HairingX/mitid_connect/tree/a15efdb68e2fa471b15bf3f5bc97f3545a83fb6b) | MIT, copyright Hundter and 2026 HairingX. `src/mitid_connect/browser_client.py`, `srp.py`, `testing.py`: async flow and a protocol-checking simulator. |
| [4] | [MitID: app update introducing QR approval](https://www.mitid.dk/en-gb/about-mitid/news/an-update-of-the-mitid-app-aims-to-reduce-fraud-and-make-it-easier-to-use-mitid-on-mobile-devices/), 2023-06-06 | Official public announcement; no code reused. Confirms QR scanning on a computer and same-device “Open MitID app,” but not the two-frame encoding. |
| [5] | [nickknissen/aula](https://github.com/nickknissen/aula), commit [`7f2bbfc6c5cd0c289f8de3b0865973588f3803b7`](https://github.com/nickknissen/aula/tree/7f2bbfc6c5cd0c289f8de3b0865973588f3803b7) | MIT, copyright 2025 Nick. `src/aula/auth/browser_client.py`, `src/aula/utils/qr.py`: current long-poll `updateCount`, app combination handling, QR rotation and presentation timing. |

No GPL/AGPL or unlicensed source was used. Numeric golden vectors in `tests/srp.rs` and `tests/crypto.rs` retain their source/commit attribution; the QR matrix golden was generated locally with Python `qrcode` 8.2, and the AES-GCM vector with Node.js `crypto`.

## QR finding: two alternating halves, not two alternatives

The repository’s “alternating QR frame stream” claim is **confirmed**, with an important precision: a `channel_validation_tqr` poll returns one `channelBindingValue` and an `updateCount`. The client splits the binding at byte length `floor(len / 2)` and creates two compact JSON payloads. The app must read both halves; they are not two login choices.[1][3][5]

```json
{"v":1,"p":1,"t":2,"h":"<first half>","uc":7}
{"v":1,"p":2,"t":2,"h":"<second half>","uc":7}
```

The frames use QR error correction M and a one-module quiet zone in the reference clients. The Rust QR module deliberately uses one byte-mode segment to match Python `qrcode`; the Rust crate’s automatic mixed-mode optimiser produced a different valid matrix before this was pinned by the golden test.[1][5]

The original browser client swaps frames every second. Aula’s current terminal presentation holds the first frame for two seconds, then swaps every second; this is client presentation behavior, not a server-provided interval. The QR pair can change when `updateCount` changes. On `channel_verified`, the QR display should disappear and the user should approve in the app.[1][5]

A separate `channel_validation_otp` poll status supplies a code to display for entry in the MitID app. This is the code-app alternative to scanning; no code length is hardcoded in Lectica because the inspected sources treat it as server data.[1][3][5]

The official announcement confirms same-device app opening and desktop QR scanning, but the two-frame and OTP wire details come only from the reverse-engineered clients.[1][3][4]

## Protocol as implemented

### 1. Generic broker input

The generic `aux` shape contains `coreClient.checksum` (base64 bytes, converted to lower-case hex `client_hash`) and `parameters.authenticationSessionId`. An optional `parameters.apiUrl` can select the MitID API origin; otherwise production is `https://www.mitid.dk/`. The broker must reuse one cookie-enabled HTTP session across the relying-party and MitID requests.[1][2][3]

`BrokerParameters` and `UniloginBroker` are the only Studica/Unilogin boundary. `from_aux` parses this known shape but deliberately does not claim where Studica or Unilogin stores it. No Studica/Unilogin URL is present in the crate.

### 2. Load and identify the authentication session

| Order | Method and path | Purpose |
| --- | --- | --- |
| 1 | `GET /mitid-core-client-backend/v1/authentication-sessions/{authenticationSessionId}` | Read `brokerSecurityContext`, `serviceProviderName`, `referenceTextHeader`, and `referenceTextBody`. |
| 2 | `PUT` same path, body `{"identityClaim":"<username>"}` | Identify the user without a password. |
| 3 | `POST /mitid-core-client-backend/v2/authentication-sessions/{authenticationSessionId}/next`, body `{"combinationId":""}` | Obtain combinations and `nextAuthenticator`. |

The service name/reference text is retained for display so the user can compare it with the app. `nextAuthenticator` supplies `authenticatorType`, `authenticatorSessionFlowKey`, `eafeHash`, and `authenticatorSessionId`. Known app combination IDs are `S3`, `S4`, and `L2`; `S3` is preferred when offered, and `S1` is the code-token path (not implemented in Lectica).[1][3][5]

If the initial authenticator is not APP, the client POSTs `/next` with the selected app combination ID. `control.identity_not_found`, `control.authentication_session_not_found`, and `control.authenticator_cannot_be_started` are mapped to typed errors without echoing the username or response body.[1][3]

### 3. Start and poll app authentication

`POST /mitid-code-app-auth/v1/authenticator-sessions/web/{authenticatorSessionId}/init-auth` with `{}` returns `pollUrl` and `ticket`. `auth.codeapp.authentication.parallel_sessions_detected` is a distinct typed error.[1][2][3]

The client POSTs the returned `pollUrl` with:

```json
{"ticket":"<ticket>","updateCount":0}
```

Older references send only `ticket`; newer Aula code includes `updateCount` and treats the poll as long-held. The implemented caller-driven outcomes are:[1][3][5]

| Wire response | Client outcome |
| --- | --- |
| `timeout` | Still pending; this is not login expiry. |
| `channel_validation_otp` | Pending with a redacted code-app challenge. |
| `channel_validation_tqr` | Pending with two QR matrices and `updateCount`. |
| `channel_verified` | Pending; channel binding is complete, await approval. |
| `OK` with `confirmation: true` | Approved; retain `payload.response` and `payload.responseSignature` for SRP. |
| `OK` with false confirmation | Rejected. |

The caller receives a 500 ms suggested delay when `updateCount` did not change and an immediate re-poll when it did. The caller owns all sleeping and UI timers.[5]

**Live-mapping caveat:** public implementations mostly turn every unrecognised poll response into a generic rejection. Lectica additionally recognises the literal status `expired` and the rejection aliases `rejected`, `cancelled`, `canceled`, and `denied`, but those exact wire strings are assumptions and must be replaced or confirmed from a real trace.

### 4. MitID SRP-6a

MitID uses a 4096-bit modulus `N` and `g = 2`; the full constant is in `src/srp.rs` and matches all three protocol implementations. The client generates 32 random bytes for `a`, computes `A = g^a mod N`, and sends minimal lower-case hex `A` as `randomA.value` to `POST .../{authenticatorSessionId}/init`. The response supplies `srpSalt.value` and `randomB.value`.[1][2][3]

For the app path:

```text
appResponse = base64_decode(payload.response)
password    = hex(SHA256(appResponse || authenticatorSessionFlowKey))
```

Let `H` be SHA-256, `dec(x)` the unsigned decimal string, `hex(x)` lower-case hexadecimal, and `PAD_N(x)` unsigned big-endian bytes left-padded with zeroes to the 512-byte modulus width. Integer hashes are interpreted as big-endian. The implementation preserves these MitID-specific deviations from ordinary SRP serialisation:[1][2][3]

```text
k  = int(H(dec(N) || PAD_N(g)))
x  = int(H(srpSalt || password))                  # salt/password are ASCII text
u  = int(H(PAD_N(A) || PAD_N(B))) mod N
S  = (B - k * g^x)^(a + u*x) mod N                # base is reduced positively mod N
K  = H(dec(S))
I  = hex(H(authenticatorSessionId))
X  = int(H(dec(N))) xor int(H(dec(g)))
M1 = hex(H(dec(X) || I || srpSalt || dec(A) || dec(B) || hex(K)))
M2 = hex(H(dec(A) || dec(int(M1)) || hex(K)))
```

`B` must be nonzero, smaller than `N`, and not a multiple of `N`. The reference explicitly checks zero/multiple; the smaller-than-`N` check is an additional safety bound. `M2` is checked before the signature is encrypted. Golden tests pin `A`, `K`, `M1`, and `M2` to Python-derived values.[1][2][3]

### 5. Bind session and service values into the proof

The client constructs this comma-separated UTF-8 message without trailing commas:[1][2][3]

```text
authenticatorSessionId,
authenticatorSessionFlowKey,
client_hash,
eafeHash,
hex(SHA256(brokerSecurityContext)),
base64(referenceTextHeader),
base64(referenceTextBody),
base64(serviceProviderName)
```

The proof sent as `flowValueProof.value` is:

```text
proofKey      = SHA256("flowValues" || hex(K))
flowValueProof = hex(HMAC-SHA256(proofKey, proofData))
```

`POST .../{authenticatorSessionId}/prove` sends `{"m1":{"value":M1},"flowValueProof":{"value":flowValueProof}}` and returns `m2.value`.[1][2][3]

### 6. Encrypt the app signature, verify, and finalize

After `M2` succeeds, the client decodes `responseSignature`, encrypts the raw signature bytes with AES-256-GCM using key `K`, no AAD, a fresh 16-byte IV, and a 16-byte tag. `encAuth` is base64 of `IV || ciphertext || tag`. `POST .../{authenticatorSessionId}/verify` sends `encAuth` and `frontEndProcessingTime`; the implementation accumulates local crypto time rather than network wait time.[1][3][5]

The older reference applies a PKCS#7-looking `pad` helper to the base64 **text** before decoding it, while current Aula decodes the signature directly. Lectica accepts canonical padded base64 and missing `=` padding and never pads the plaintext. This discrepancy needs a live encoding check; the deterministic AES construction itself is pinned by an independent Node.js vector.[1][5]

Finally:

1. `POST /mitid-core-client-backend/v2/authentication-sessions/{authenticationSessionId}/next` with `{"combinationId":""}` returns `nextSessionId`.
2. `PUT /mitid-core-client-backend/v1/authentication-sessions/{nextSessionId}/finalization` returns `authorizationCode`.
3. `AuthResult` hands that secret to the broker boundary. Its `Debug` output is redacted.[1][2][3]

## Confidence by protocol step

Confidence means strength and independence of reference evidence, **not** live production validation.

| Step | Confidence | Basis / remaining uncertainty |
| --- | --- | --- |
| Generic `aux` checksum/session extraction | High (reference-only) | Three clients agree. Studica’s location and exact fields are unmapped.[1][2][3] |
| Session GET, identity PUT, `/next` | High (reference-only) | Consistent paths and fields across clients; current production headers/status variants still need capture.[1][2][3] |
| APP selection (`S3`, fallback `S4`/`L2`) | Medium-high | `S3` is common; fallback IDs come from newer clients. Confirm against the user’s account.[1][3][5] |
| App init and normal poll progression | High (reference-only) | Init, ticket, TQR/OTP/verified/OK progression agrees. Rejection/expiry strings remain low confidence.[1][3][5] |
| `updateCount` long-poll behavior | Medium-high | Current Aula documents and tests it; older clients omit it. Confirm server hold/retry expectations.[5] |
| Two QR payloads and alternation | High | Multiple clients construct the same payloads; matrix golden matches Python. Exact production animation timing is medium confidence.[1][3][5] |
| SRP group and encodings | High | Three implementations and independent golden vectors agree.[1][2][3] |
| App password and flow-value HMAC | High | Three implementations agree; HMAC has a golden vector.[1][2][3] |
| AES-GCM layout | High for algorithm; medium for base64 edge cases | References agree on 16-byte IV/tag and layout; signature text padding differs.[1][3][5] |
| `frontEndProcessingTime` | Medium | Newer code excludes network time; whether current server validates a particular range is unknown.[3][5] |
| Final `/next` and finalization code | High (reference-only) | Consistent across clients; broker callback remains unmapped.[1][2][3] |
| STIL `security-check.stil.dk` bot check | Low | The host comes from Lectica’s product spec, not the MitID references. Detection is implemented but only synthetic-tested. |
| Studica → Unilogin → MitID and code exchange | Unverified | No authoritative Studica trace was available; no URLs are guessed. |

## Exact live-capture checklist for the human

Capture one successful login and, where safe, one cancellation/expiry with browser developer tools “Preserve log” enabled. Keep the raw HAR outside the repository. Record parameter names, types, lengths, and sanitised examples only; redact usernames, CPR, cookies, tickets, session IDs, client secrets, app responses/signatures, authorization codes, and tokens before sharing.

### A. Studica and Unilogin bootstrap

1. What is the exact initial Studica login request (method, host, path, query)? Record `client_id`, `redirect_uri`, `response_type`, `scope`, `state`, `nonce`, PKCE fields, and any school/tenant selector.
2. What is the complete ordered redirect chain (each status and `Location`) through Unilogin and MitID? Which requests are navigations versus XHR/fetch? Which cookie **names** are set at each hop?
3. Does the school insert Microsoft Entra ID, another SSO page, identity selection, or a Unilogin confirmation form? Capture method, action, and hidden-field names for that branch.
4. Where exactly is `aux` found: inline script, HTML attribute, JSON response, form field, or a second endpoint? Which request produces it?
5. Does `aux.parameters` include `apiUrl` or other required values? What are the exact `coreClient` and `parameters` field names? Is the origin production or pre-production?
6. Which bootstrap headers are required: `Origin`, `Referer`, `User-Agent`, `Accept`, `x-correlation-id`, or a correlation/conversation ID? Must the broker and MitID share one cookie jar?

### B. Current MitID core requests

7. Confirm the three initial request methods/paths and success statuses (session GET, identity PUT, `/next` POST). Which optional/volatile response fields appear beyond those implemented?
8. Which combinations are offered for the target account, and what is the initial `nextAuthenticator.authenticatorType`? Is selecting `S3` accepted? Record combination item names and error codes, not user data.
9. What are the exact `init-auth` response `pollUrl` origin/path and required headers? How are parallel sessions, missing sessions, and rate limits encoded (HTTP status and `errorCode`)?
10. Does the live poll request include `updateCount`, and does it start at zero? How long is a long poll held, and what client/read timeout is safe? What retry delay does the web client use when the count is unchanged?
11. Capture the normal status order for both TQR and code-app variants. For user cancellation, rejection, expiry, and timeout, what are the exact HTTP statuses, `status`, `confirmation`, and `errorCode` values? In particular, confirm or replace Lectica’s assumed `expired` and rejection aliases.
12. For TQR, record sanitised payload keys/types, binding length and split rule, and how `updateCount` changes. Measure first-frame and subsequent display durations in the official web client. Confirm when the QR disappears.
13. For code-app, record only the code’s length/character set and when it changes. Does the app choose the variant, or can the user switch between QR and code entry?

### C. SRP, signature, and finalization

14. Confirm `randomA`, `randomB`, `srpSalt`, `m1`, `flowValueProof`, and `m2` wrappers and value encodings. Record lengths only for sanitised comparison; do not retain live secrets.
15. Is `responseSignature` canonical padded base64, unpadded base64, or another encoding? Record its encoded and decoded lengths and whether the official client calls a padding helper. Do not share the signature.
16. Which requests include `frontEndProcessingTime`, and is it required? Does the official client measure only local computation or include request latency?
17. Confirm the final `/next` response (`nextSessionId`, errors), finalization method/path/status, and `authorizationCode` field.
18. Where is the authorization code sent next: query parameter, hidden form, POST body, or `Location`? Record the exact callback request, parameter names, and how `state`, `nonce`, and PKCE are validated.
19. What additional redirects/forms follow code exchange before Studica is logged in? Which Studica cookie/token names and expiry fields result? Is there a refresh token or only a session cookie?

### D. STIL bot challenge

20. On a VPN or another triggering environment, which request redirects to `security-check.stil.dk`? Is the host seen in `Location`, as the final navigation URL, or only in HTML/JavaScript? Record the status and chain.
21. Does the challenge return to the original flow automatically, and which state/cookie names must be preserved? What user guidance and retry behavior are safe? Do not automate or bypass the challenge.

## Offline verification included

- Python-derived SRP vectors for public key, session key, client proof, and server proof.
- Independent Python app-password/flow-message values and reference HMAC vector.
- Independent Node.js AES-256-GCM vector.
- Python `qrcode` matrix hash, exact payload tests, odd-length split, frame timing, and redaction.
- Fully mocked begin/poll/finish transitions with literal URL/method/body assertions, code-app and QR challenges, approval, rejection, expiry, malformed JSON, invalid state, and synthetic STIL bot-challenge detection.
- Generic `aux` parsing and secret-redaction checks. No test requires network access.

## Sources

[1] https://github.com/Hundter/MitID-BrowserClient
[2] https://github.com/Saturate/mitid-cli
[3] https://github.com/HairingX/mitid_connect
[4] https://www.mitid.dk/en-gb/about-mitid/news/an-update-of-the-mitid-app-aims-to-reduce-fraud-and-make-it-easier-to-use-mitid-on-mobile-devices
[5] https://github.com/nickknissen/aula
