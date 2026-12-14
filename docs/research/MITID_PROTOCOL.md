# MitID app-login protocol research

## Scope and verification status

This document describes the Studica MitID-route hop chain and the protocol core implemented in
`crates/mitid-auth/`: KMD OAuth authorization, KMD SAML idpproxy, Unilogin broker, NemLog-in
bootstrap, MitID app authentication, SRP-6a, QR/code-app channel binding, and return of the OAuth
`code`/`state`. The school-portal password route is out of scope.

No live requests were made for this work. Evidence marked **capture-verified** comes from an
owner-provided, sanitized successful MitID-route capture and an aborted capture, inspected only as
request/response structure, field names, and safe protocol constants. Committed fixtures are
hand-written synthetic reproductions, not copied response bodies. Evidence marked **reference-only**
comes from the public implementations below. **Assumed** means a live check is still required.

The successful capture confirms the happy path through the final KMD redirect. The aborted capture
follows the same hops through NemLog-in `/login/mitid/initialize`, then stops before the MitID core
session GET; it does not provide rejection, cancellation, expiry, or bot-challenge wire examples.
All inspected public implementations are MIT-licensed; the Rust implementation was written from the
protocol behavior rather than copied wholesale.[1][3][5]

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

## Studica hop chain (capture-verified)

The table is the successful navigation/XHR sequence. Static assets and browser `OPTIONS` CORS
preflights are omitted; the preflights appeared before the cross-origin MitID calls and are not
needed by a non-browser HTTP client. Query values, form values, cookies and identifiers are not
reproduced.

| Order | Method | Host and path template | Purpose and fields (by name) |
| --- | --- | --- | --- |
| 1 | GET | `identity.kmd.dk/adfs/oauth2/authorize/` | OAuth + PKCE start. Query: `client_id`, `redirect_uri`, `response_type`, `scope`, `state`, `nonce`, `code_challenge`, `code_challenge_method`, `domain_hint`. 302 to the same path. |
| 2 | GET | `identity.kmd.dk/adfs/oauth2/authorize/` | `domain_hint` is replaced by `RedirectToIdentityProvider`; the other OAuth query names remain. 302 to KMD idpproxy. |
| 3 | GET | `idpproxy.identity.kmd.dk/saml/v1.0/ServiceProviderInitiatedLogin/unilogin-idp-prod` | SAML SP-initiated login. Query: `SAMLRequest`, `RelayState`, `SigAlg`, `Signature`. 302 to Unilogin. |
| 4 | GET | `broker.unilogin.dk/auth/realms/broker/protocol/saml-stil` | Unilogin choice page with the same four SAML query names. 200 HTML form. |
| 5 | POST | `broker.unilogin.dk/auth/realms/broker/login-actions/authenticate` | Choose MitID with form `selectedIdp=nemlogin3`. Query: `session_code`, `execution`, `client_id`, `tab_id`, `client_data`. 303. |
| 6 | GET | `broker.unilogin.dk/auth/realms/broker/broker/nemlogin3/login` | Start the NemLog-in broker. Query: `session_code`, `client_id`, `tab_id`. 302 to `login.nemlog-in.dk`. |
| 7 | GET | `login.nemlog-in.dk/idp/saml/3.0/` | SAML hand-off with `SAMLRequest`, `RelayState`, `SigAlg`, `Signature`. 307 to `nemlog-in.mitid.dk`. |
| 8 | GET | `nemlog-in.mitid.dk/idp/saml/3.0/` | Preserve the same SAML query. 302 to `/login/mitid`. |
| 9 | GET | `nemlog-in.mitid.dk/login/mitid` | 200 HTML form. Hidden names: `__RequestVerificationToken`, `NewCulture`, `MitIDUseConfirmed`, `MitIDAuthCode`, `MitIDAuthenticationCancelled`, `MitIDCoreClientError`, `SessionStorageActiveSessionUuid`, `SessionStorageActiveChallenge`. Inline script supplies `uuid` and `challenge`; those are distinct from the later MitID `authenticationSessionId` and `correlationId`. |
| 10 | POST | `nemlog-in.mitid.dk/login/mitid/initialize` | Form: `__RequestVerificationToken`, `SessionStorageActiveSessionUuid`, `SessionStorageActiveChallenge`. Response fields: `Algorithm`, `Aux`, `Checksum`, `CoreClientUrl`. Observed headers: `Origin`, `Referer`, `X-Requested-With`. |
| 11 | GET | `www.mitid.dk/mitid-core-client-backend/v1/authentication-sessions/{authenticationSessionId}` | Read `brokerSecurityContext`, `serviceProviderName`, `referenceTextHeader`, `referenceTextBody`, `userIdentificationStep`. |
| 12 | GET | `www.mitid.dk/mitid-core-client-backend/v2/help/areas?language` | Optional help content. Observed in the browser but intentionally not called by Lectica. |
| 13 | PUT | `www.mitid.dk/mitid-core-client-backend/v1/authentication-sessions/{authenticationSessionId}` | Body `identityClaim`; 200 empty response. |
| 14 | POST | `www.mitid.dk/mitid-core-client-backend/v2/authentication-sessions/{authenticationSessionId}/next` | Body `combinationId` (empty). Response includes `errors`, `combinations`, `defaultCombinationId`, `nextAuthenticator`, `nextSessionId`, `selectCombination`, `flowCancelled`. |
| 15 | POST | `www.mitid.dk/mitid-code-app-auth/v1/authenticator-sessions/web/{authenticatorSessionId}/init-auth` | Body `{}` when no caller risk data is supplied (empty `riskdata` is omitted). Response: `pollUrl`, `ticket`, `channelBindingValueAppSwitch`. |
| 16 | POST | `www.mitid.dk/mitid-code-app-state-notifier/poll` | Body `ticket`, `updateCount`. Captured sequence: `channel_validation_tqr` (`channelBindingType=TQR`, `channelBindingValue`, count 1), `channel_verified` (count 2), `OK` with `confirmation=true` and `payload.response`/`payload.responseSignature` (count 3). |
| 17 | POST | `www.mitid.dk/mitid-code-app-auth/v1/authenticator-sessions/web/{authenticatorSessionId}/init` | Body `randomA.value`; optional `riskdata` is omitted by default. Response: `pbkdf2Salt`, `srpSalt.value`, `randomB.value`. |
| 18 | POST | `www.mitid.dk/mitid-code-app-auth/v1/authenticator-sessions/web/{authenticatorSessionId}/prove` | Body `m1.value`, `flowValueProof.value`; optional `riskdata` is omitted by default. Response `m2.value`. |
| 19 | POST | `www.mitid.dk/mitid-code-app-auth/v1/authenticator-sessions/web/{authenticatorSessionId}/verify` | Body `encAuth`, `frontEndProcessingTime`; optional `riskdata` is omitted by default. The capture has no final HTTP status for this request; see remaining unknowns. |
| 20 | POST | `www.mitid.dk/mitid-core-client-backend/v2/authentication-sessions/{authenticationSessionId}/next` | Empty `combinationId`; `nextAuthenticator=null`, `errors=null`, and a finalization `nextSessionId`. |
| 21 | PUT | `www.mitid.dk/mitid-core-client-backend/v1/authentication-sessions/{nextSessionId}/finalization` | JSON body `{}` (not a bodyless PUT). Response `authorizationCode`. |
| 22 | POST | `nemlog-in.mitid.dk/login/mitid` | Form: verification token, empty `NewCulture`, `MitIDUseConfirmed=True`, `MitIDAuthCode`, empty `MitIDAuthenticationCancelled`, empty `MitIDCoreClientError`, and the two session-storage values. 200 auto-form with `SAMLResponse`, `RelayState`. |
| 23 | POST | `broker.unilogin.dk/auth/realms/broker/broker/nemlogin3/endpoint` | Post `SAMLResponse`, `RelayState`. 302 to `login-actions/post-broker-login`. |
| 24 | GET | `broker.unilogin.dk/auth/realms/broker/login-actions/post-broker-login` | 200 confirmation form. Query includes `client_id`, `tab_id`, `client_data`. |
| 25 | POST | `broker.unilogin.dk/auth/realms/broker/login-actions/post-broker-login` | Empty form submission (the `accept` button supplies no field). Query adds `session_code`, `execution`. 302 to `after-post-broker-login`. |
| 26 | GET | `broker.unilogin.dk/auth/realms/broker/broker/after-post-broker-login` | 200 auto-form with `SAMLResponse`, `RelayState` for KMD idpproxy. |
| 27 | POST | `idpproxy.identity.kmd.dk/saml/v1.0/IdentityProviderLoginResponse/unilogin-idp-prod` | Post `SAMLResponse`, `RelayState`. 200 auto-form for `identity.kmd.dk/adfs/ls/`. |
| 28 | POST | `identity.kmd.dk/adfs/ls/` | Post `SAMLResponse`, `RelayState`. 302 to `app.studica.dk/?code&state`; Lectica reads this location and does not follow it. |

Request cookie **names** observed (passive evidence, not proof that every cookie is required):
KMD uses `KISelectedIdP_<opaque>` and later `KISession`, `MSISContext<opaque>`,
`MSISIPSelectionSession`; idpproxy uses `fl_<opaque>`; Unilogin uses `AUTH_SESSION_ID`,
`KC_AUTH_SESSION_HASH`, `KC_RESTART`, `RECENTLY_USED_IDP`, `stil_generic_persist`; NemLog-in uses
`AuthnTicket`, `Challenge`, `Flow`, `SessionUuid`, `__RequestVerificationToken` and `ADRUM*`; MitID
core requests carry `ADRUM`. One cookie-keeping transport is used for the whole chain.

The KMD token exchange and Studica API calls after the OAuth redirect belong to `studica-api`, not
this crate.

## Protocol as implemented

### 1. NemLog-in bootstrap input

The initialize response supplies `Algorithm`, `Aux`, `Checksum`, and `CoreClientUrl`. `Aux` is
base64 JSON with this structure (values omitted):

```json
{
  "coreClient": {
    "algorithm": "SHA256",
    "checksum": "<base64 core-client checksum>",
    "coreClientHideHelpLink": "<string>",
    "url": "<coreclient.js URL>"
  },
  "parameters": {
    "apiUrl": "https://www.mitid.dk/mitid-core-client-backend/v1/",
    "assetsUrl": "<URL>",
    "authenticationSessionId": "<opaque>",
    "correlationId": "<opaque>",
    "filtersPresent": "<string>",
    "language": "<string>",
    "logKey": "<opaque>",
    "logUrl": "<URL>"
  }
}
```

`coreClient.checksum` is decoded to lower-case hex `client_hash`, and `parameters.apiUrl` selects the
MitID API origin. The top-level `Checksum` is the **bootstrapper** checksum and differs from
`Aux.coreClient.checksum`; `CoreClientUrl` names `bootstrapper.<hash>.js`, while `Aux.coreClient.url`
names `coreclient.<hash>.js`. The flow-value proof must use the latter checksum, as the existing
`BrokerParameters::from_aux` does.

The captured `correlationId` equals both `nextAuthenticator.additionalParameters.X_Correlation_ID`
and the `X-Correlation-ID` header on every core/app request. Core requests have
`Origin: https://nemlog-in.mitid.dk`; code-app requests additionally carry
`MITID-CH-UA-Platform-Version`. The implementation sends the first two from bootstrap data and
allows the platform-version value to be supplied without logging it. Whether any of these headers is
mandatory cannot be established from a successful capture alone.

### 2. Load and identify the authentication session

| Order | Method and path | Purpose |
| --- | --- | --- |
| 1 | `GET /mitid-core-client-backend/v1/authentication-sessions/{authenticationSessionId}` | Read `brokerSecurityContext`, `serviceProviderName`, `referenceTextHeader`, and `referenceTextBody`. |
| 2 | `PUT` same path, body `{"identityClaim":"<username>"}` | Identify the user without a password. |
| 3 | `POST /mitid-core-client-backend/v2/authentication-sessions/{authenticationSessionId}/next`, body `{"combinationId":""}` | Obtain combinations and `nextAuthenticator`. |

The service name/reference text is retained for display so the user can compare it with the app. `nextAuthenticator` supplies `authenticatorType`, `authenticatorSessionFlowKey`, `eafeHash`, and `authenticatorSessionId`. In the successful capture the only offered/default combination is `L2`, `nextAuthenticator.authenticatorType` is already `APP`, `selectCombination` is false, and `errors` is `null`; no second selection request occurs. The DTO accepts both `errors: null` and an array. Reference-only fallbacks remain `S3`, `S4`, then `L2`; `S1` is the code-token path (not implemented in Lectica).[1][3][5]

If the initial authenticator is not APP, the client POSTs `/next` with the selected app combination ID. `control.identity_not_found`, `control.authentication_session_not_found`, and `control.authenticator_cannot_be_started` are mapped to typed errors without echoing the username or response body.[1][3]

### 3. Start and poll app authentication

`POST /mitid-code-app-auth/v1/authenticator-sessions/web/{authenticatorSessionId}/init-auth` returns `pollUrl`, `ticket`, and `channelBindingValueAppSwitch`. Lectica's default request body is `{}`: `riskdata` is omitted when empty, matching the public clients, and the first live attempt confirmed that entries with empty values were rejected with HTTP 400. `RiskData` still allows a caller to supply real, non-secret client metadata. `auth.codeapp.authentication.parallel_sessions_detected` remains a reference-only typed error.[1][2][3]

The client POSTs the returned `pollUrl` with:

```json
{"ticket":"<ticket>","updateCount":0}
```

Older references send only `ticket`; newer Aula code includes `updateCount` and treats the poll as long-held. The capture confirms that the first request uses `updateCount: 0`, then 1 and 2, and that the returned count is echoed in the next request. The implemented caller-driven outcomes are:[1][3][5]

| Wire response | Client outcome |
| --- | --- |
| `timeout` | Still pending; this is not login expiry. |
| `channel_validation_otp` | Pending with a redacted code-app challenge. |
| `channel_validation_tqr` | Pending with two QR matrices and `updateCount`. |
| `channel_verified` | Pending; channel binding is complete, await approval. |
| `OK` with `confirmation: true` | Approved; retain `payload.response` and `payload.responseSignature` for SRP. |
| `OK` with false confirmation | Rejected. |

The owner used the **QR variant**: the first captured poll is `channel_validation_tqr` with
`channelBindingType: TQR`, followed by `channel_verified` and approval. No `channel_validation_otp`
response occurs, so this capture does not validate the code-entry variant. `init-auth` can still
trigger an app notification; the poll shapes, not the presence of `channelBindingValueAppSwitch`,
show which channel the user actually completed.

#### Same-device sign-in (app switch)

On a phone the MitID app is on the same device, so the QR channel binding cannot be scanned. The
mobile flow below was read from MitID's public code-app authenticator script (the
`nextAuthenticator.eafeUrl` bundle, `mitid-auth-code-app-bundle.<hash>.js`) and verified live on
Android in Lectica:

1. Before `init-auth`, the client reports the channel in its risk data, which MitID's script sends
   with every code-app request: `{"pc":"device","pt":"channelBinding","obs":"AppSwitch"}` (the
   alternatives are `QR`, `TQR` and `OTP`). Without it MitID treats the request as coming from
   another device: the app accepts the link below but asks for a QR scan after approval.
2. The client opens `<host>?ticket=<channelBindingValueAppSwitch>&returnUrl=<browser>`, where `<host>`
   is `nextAuthenticator.additionalParameters["MitID.CodeApp.appSwitch.androidWebHostUrl"]` (live:
   `https://appswitch.mitid.dk/`; iOS uses `...iosWebHostUrl`) and the ticket is URL-encoded. The
   MitID app handles the link as an Android App Link. `returnUrl` names the browser the app switches
   back to after approval (`Chrome`, `SamsungBrowser`, ...); the script sends `undefined` for an
   unrecognised browser, which leaves the user in the MitID app. Lectica, which is not a browser,
   sends `undefined`. Apps registered with NemLog-in instead receive `MitID.CodeApp.appSwitch.hostUrl`
   and a `returnAppUrl`, which Studica's client does not have.
3. The poll then goes `channel_verified` -> `OK` without a `channel_validation_tqr` step. In a TQR
   state the script moves the link's ticket to the poll's `channelBindingValue`; a poll body with
   `renewChannelBindingValueAppSwitch: true` asks for a fresh value, answered with status
   `channel_appswitch_renewed`.

Android cuts the network of an app in the background or behind the lock screen. The poll that
should collect the approval therefore fails while the user is in the MitID app; MitID keeps the
approval until a poll succeeds, so the client must keep retrying until it is back in front.

The caller receives a 500 ms suggested delay when `updateCount` did not change and an immediate re-poll when it did. The caller owns all sleeping and UI timers.[5]

**Live-mapping caveat:** public implementations mostly turn every unrecognised poll response into a generic rejection. Lectica additionally recognises the literal status `expired` and the rejection aliases `rejected`, `cancelled`, `canceled`, and `denied`, but those exact wire strings are assumptions and must be replaced or confirmed from a real trace.

### 4. MitID SRP-6a

MitID uses a 4096-bit modulus `N` and `g = 2`; the full constant is in `src/srp.rs` and matches all three protocol implementations. The client generates 32 random bytes for `a`, computes `A = g^a mod N`, and sends minimal lower-case hex `A` as `randomA.value` to `POST .../{authenticatorSessionId}/init`. The reference-authoritative response shape keeps `srpSalt` wrapped as `{ "value": ... }`, like `randomB`; the deserializer also tolerates a bare string for compatibility. `pbkdf2Salt` is present but unused by this SRP path. Sanitized HAR inventory cannot override these object shapes because redaction collapses objects to strings.[1][2][3]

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

The proof sent in the `flowValueProof: { "value": ... }` wrapper is:

```text
proofKey      = SHA256("flowValues" || hex(K))
flowValueProof = hex(HMAC-SHA256(proofKey, proofData))
```

`POST .../{authenticatorSessionId}/prove` sends `{"m1":{"value":M1},"flowValueProof":{"value":flowValueProof}}` with `riskdata` omitted when empty, and returns `m2.value`. The wrapper shape follows the public MitID reference clients; sanitized captures cannot be used to infer a different shape for redacted objects.[1][2][3]

### 6. Encrypt the app signature, verify, and finalize

After `M2` succeeds, the client decodes `responseSignature`, encrypts the raw signature bytes with AES-256-GCM using key `K`, no AAD, a fresh 16-byte IV, and a 16-byte tag. `encAuth` is base64 of `IV || ciphertext || tag`. `POST .../{authenticatorSessionId}/verify` sends `encAuth` and `frontEndProcessingTime`; the implementation accumulates local crypto time rather than network wait time.[1][3][5]

The older reference applies a PKCS#7-looking `pad` helper to the base64 **text** before decoding it, while current Aula decodes the signature directly. Lectica accepts canonical padded base64 and missing `=` padding and never pads the plaintext. This discrepancy needs a live encoding check; the deterministic AES construction itself is pinned by an independent Node.js vector.[1][5]

Finally:

1. `POST /mitid-core-client-backend/v2/authentication-sessions/{authenticationSessionId}/next` with `{"combinationId":""}` returns `nextSessionId` and `errors: null`.
2. `PUT /mitid-core-client-backend/v1/authentication-sessions/{nextSessionId}/finalization` with JSON `{}` returns `authorizationCode`.
3. `StudicaLogin` posts that code as `MitIDAuthCode` to NemLog-in, follows the three SAML forms, and extracts the OAuth `code`/`state` from KMD's final `Location` without requesting `app.studica.dk`. `AuthorizationResponse` redacts both values from `Debug`.[1][2][3]

## Caller-driven Studica API

`StudicaLogin<T: HttpTransport>` owns one transport for the entire chain. Its public entry points
are:

```text
start(transport, authorize_url: Url, redirect_prefix: Url)
    -> Future<Result<StudicaLogin<T>, MitIdError>>
submit_username(&mut self, username: &str)
    -> Future<Result<AppChallenge, MitIdError>>
poll(&mut self)
    -> Future<Result<PollOutcome, MitIdError>>
finish(&mut self)
    -> Future<Result<AuthorizationResponse, MitIdError>>
```

After `start`, `state()` is `NeedsUsername`; `submit_username` changes it to `AwaitingApp`. Poll
continues to return `Pending`/`Approved`; rejection, cancellation, expiry, malformed pages and bot
checks become typed `MitIdError` values with static hop names. `finish` is valid only after approval.
`AuthorizationResponse::{code,state,into_parts}` gives the other lane the values it needs for state
validation and code exchange. There are no UI callbacks or background timers.

`ReqwestTransport::new` enables cookies, disables automatic redirects, and applies 10-second connect
and 30-second request timeouts. App polls override only the whole-request timeout to 60 seconds,
covering MitID's roughly 25-second long-poll with margin; the desktop driver also has a ten-minute
overall deadline. A dropped poll or HTTP 5xx yields up to two caller-delayed retries with the same
ticket and `updateCount`; 4xx responses are never retried. The transport sends a configurable
Chrome-on-Windows User-Agent (the maintained Aula client's shape) because STIL fingerprints
non-browser clients. Responses are streamed into bounded buffers (8 MiB JSON, 2 MiB HTML). HTML
forms are parsed with the MIT-licensed `html5gum` tokenizer; only hidden values and explicit IdP
button choices are retained, never password/text inputs. Redirects and form actions are restricted
to the mapped HTTPS hosts, `security-check.stil.dk` maps to `BotChallenge`, and the Studica redirect
is parsed without being followed. Broker-supplied `apiUrl` and `pollUrl` values must use HTTPS on
`mitid.dk` or a subdomain (proper domain-label boundary and default port only), so alternate MitID
poll hosts remain valid. Explicit endpoint injection remains available for offline simulators and
loopback tests.[5]

## Confidence by protocol step

Confidence distinguishes structural capture evidence from mathematical/reference evidence. A live owner
run reached a successful KMD OAuth token exchange; post-exchange session bootstrap remains unverified.

| Step | Status | Basis / remaining uncertainty |
| --- | --- | --- |
| Full KMD → idpproxy → Unilogin → NemLog-in chain | Capture-verified | One successful account/client; institutions or changed broker pages can add hops. The aborted capture matches through initialize. |
| `Aux` extraction and checksum selection | Capture-verified | Initialize `Aux` shape and base64 JSON confirmed; top-level bootstrapper checksum must not replace `Aux.coreClient.checksum`. |
| Session GET, identity PUT, `/next` | Capture-verified | Methods, versions, paths, statuses and field shapes match. `errors: null` is now accepted. |
| APP selection | Capture-verified for `L2`; reference-only for fallbacks | Captured account offers only `L2`, already APP. `S3`/`S4` preferences were not exercised. |
| App init and successful poll progression | Capture-verified for poll progression; request fix live-observed | TQR count 1, verified count 2, OK count 3, `updateCount` starting at zero. Empty risk-data entries produced HTTP 400; the default is now `{}` with the field omitted. Timeout/retry timing and failure statuses remain unverified. |
| QR vs code-entry choice | Capture-verified for QR | TQR was used. OTP remains reference-only. |
| `randomA`, `randomB`, `srpSalt`, `m1`, `flowValueProof`, `m2` | Reference-authoritative shapes | These values use `{ "value": ... }` wrappers; bare `srpSalt` is accepted only as a compatibility fallback. Redaction prevents independent live proof recomputation. |
| SRP group, encodings, app password, flow HMAC | Reference + golden vectors | Multiple implementations and independent vectors agree; no live secrets were retained.[1][2][3] |
| AES-GCM layout and signature base64 | Algorithm reference + golden vector; encoding assumed | Sanitizer redaction prevents checking real signature padding/length. Existing padded/unpadded decoder remains intentionally tolerant.[1][3][5] |
| `frontEndProcessingTime` | Field presence capture-verified; semantics assumed | It is numeric and sent on `verify`; whether local-only timing is required is unknown. |
| Verify response status/body | Assumed 2xx | Capture records the request but no completed status/body. The following `/next` and finalization succeeded in the browser. |
| Final `/next` and finalization | Capture-verified | `nextSessionId`, `errors: null`, finalization path, JSON `{}` body and `authorizationCode` confirmed. |
| Risk-data values | Empty-entry rejection live-observed; optional values unknown | Empty entries produced HTTP 400. Lectica omits `riskdata` by default; caller-supplied metadata and optional platform-version metadata still need live acceptance testing. |
| Rejection, cancellation and expiry strings | Assumed + synthetic tests | Neither capture contains a terminal failure response. `expired`, `rejected`, `cancelled`, `canceled`, and `denied` still need confirmation. |
| STIL `security-check.stil.dk` bot check | Synthetic only | The host was not observed in either capture. Detection stops before following the redirect; no challenge automation is attempted. |
| Cookie/header necessity | Observed, not proven required | Cookie names, `Origin`, correlation and platform-version header presence are known. Only a live request can establish which omissions are accepted. |

## Live-capture checklist: verified and outstanding

The original checklist is retained below with its current status. Any new capture must keep raw HARs
outside the repository and share only sanitized structure. Never retain usernames, CPR, cookies,
tickets, session IDs, client secrets, app responses/signatures, authorization codes, or tokens.

| Item | Status after this mapping |
| --- | --- |
| 1. Initial OAuth request and parameters | **Verified structurally.** Host, path, methods and query names in hop 1. PKCE/client values are built by `studica-api`. |
| 2. Ordered chain and cookie names | **Verified structurally.** All 28 hops and observed request cookie names are listed above. Cookie necessity remains open. |
| 3. Institution/SSO/confirmation pages | **Verified for this route.** Unilogin IdP choice and post-broker confirmation are hops 4–5 and 24–25. No school-specific SSO appears; other institutions can still differ. |
| 4. Exact `aux` location | **Verified.** NemLog-in `/login/mitid/initialize` returns `Aux`, a base64 JSON value. |
| 5. `aux.parameters` and origins | **Verified.** Field names and production `apiUrl` are listed above; checksum/bootstrapper distinctions are confirmed. |
| 6. Required bootstrap headers and cookie sharing | **Partially verified.** `Origin`, `Referer`, `X-Requested-With`, correlation and cookie names were observed. Which are mandatory still needs a live request. |
| 7. Initial core requests and statuses | **Verified.** Session GET, identity PUT and `/next` match; additional response shapes are recorded. |
| 8. Offered combinations and APP selection | **Partially verified.** This account offers/uses `L2` and immediately returns APP. `S3` selection was not exercised. |
| 9. `init-auth` URL, headers and error encodings | **Partially verified.** `pollUrl`, ticket and request headers are known. Parallel-session, missing-session and rate-limit wire errors remain unknown. |
| 10. `updateCount` and long-poll timing | **Partially verified.** Counts start at zero and advance 1/2/3. One timing sample is not enough to choose timeout/retry policy. |
| 11. Normal/failure status order | **Partially verified.** TQR → verified → OK is confirmed. Code-app, cancellation, rejection, expiry and timeout failure shapes remain open. |
| 12. TQR binding and presentation | **Partially verified.** Payload keys/types and count changes are known. Redaction prevents useful binding-length comparison; browser presentation timing was not measured. |
| 13. Code-app variant | **Not verified.** No OTP response occurred in this capture. |
| 14. SRP wrappers and encodings | **Reference-authoritative shapes.** `srpSalt` and `flowValueProof` use the documented `{ "value": ... }` wrappers, as do the other listed values. Live values remain redacted. |
| 15. `responseSignature` base64 padding | **Not verified.** The sanitizer replaced the value, so encoded/decoded lengths and padding cannot be inferred. |
| 16. `frontEndProcessingTime` | **Partially verified.** It is numeric on `verify`; necessity and timing semantics remain open. |
| 17. Final `/next` and finalization | **Verified.** Includes `errors: null`, `nextSessionId`, finalization `{}` body and `authorizationCode`. |
| 18. MitID callback and OAuth return | **Verified.** MitID code is a NemLog-in form field; OAuth code/state are final `Location` query values. State/nonce/PKCE validation belongs to the other lane. |
| 19. Later Studica login/token behavior | **Chain verified to OAuth code.** Token exchange/refresh behavior is outside this lane and belongs to `studica-api`. |
| 20. STIL challenge trigger/location | **Not observed.** Only synthetic redirect detection is tested. |
| 21. STIL return/retry behavior | **Not observed.** No challenge automation or bypass should be attempted. |

### What still needs a live owner-app test

1. Complete the real chain once with the MitID app, confirming QR display/approval and that no request is made to `app.studica.dk` before the other lane deliberately handles the callback.
2. Confirm acceptance of the default empty-object `init-auth` body and omitted `riskdata` fields. Empty-valued entries were rejected with HTTP 400 on the first attempt. If real metadata is ever required, supply non-secret client values through `RiskData`, then record only the resulting field shapes/error codes.
3. Confirm that inline NemLog-in `uuid`/`challenge` values are accepted on both initialize and final postback, including a fresh session and a page reload/retry.
4. Record the completed `verify` HTTP status and only padding/length metadata for `responseSignature`; do not retain the signature.
5. Capture safe rejection, cancellation and expiry paths to replace the assumed status strings. Capture the STIL challenge only if it occurs naturally; never bypass it.
6. Exercise code-app OTP separately if that variant is to be supported, and test another school/client if available for broker-page variation.
7. Let the `studica-api` lane validate `state`, exchange the code with the original PKCE verifier, and complete one authenticated API call. This lane deliberately does not perform those steps.

## Offline verification included

- Python-derived SRP vectors for public key, session key, client proof, and server proof.
- Independent Python app-password/flow-message values and reference HMAC vector.
- Independent Node.js AES-256-GCM vector.
- Python `qrcode` matrix hash, exact payload tests, odd-length split, frame timing, and redaction.
- Fully mocked begin/poll/finish transitions with literal URL/method/body assertions, code-app and QR challenges, approval, rejection, expiry, malformed JSON, invalid state, and synthetic STIL bot-challenge detection.
- Generic and NemLog-in `Aux` parsing, including JSON-string encoded initialize data and secret-redaction checks.
- A scripted 29-request synthetic chain from the KMD authorize URL through app approval and all SAML posts to OAuth `code`/`state`, asserting request order, methods, URLs, fields, correlation headers and that neither Studica nor the STIL challenge host is requested.
- Synthetic HTML fixtures for every auto-form plus tokenizer tests for attribute order, quoting and entities; password/text inputs are ignored.
- Typed cancellation, rejection, expiry, NemLog-in error, unexpected-page and STIL bot-challenge paths, with response bodies and secret values excluded from error text. No test requires network access.

## Sources

[1] https://github.com/Hundter/MitID-BrowserClient
[2] https://github.com/Saturate/mitid-cli
[3] https://github.com/HairingX/mitid_connect
[4] https://www.mitid.dk/en-gb/about-mitid/news/an-update-of-the-mitid-app-aims-to-reduce-fraud-and-make-it-easier-to-use-mitid-on-mobile-devices
[5] https://github.com/nickknissen/aula
