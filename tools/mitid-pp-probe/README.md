# `mitid-pp-probe`

Opt-in CLI that drives `mitid-auth`'s public `MitIdClient` API against MitID's
public pre-production test environment (`https://pp.mitid.dk`) using a
fictitious test identity, to catch MitID core-client protocol drift early.

The NemLog-in and Studica login hops are out of scope here (there are no public
test equivalents for Studica/KMD/Unilogin).

## Safety guarantees

- **Hard-pinned to `https://pp.mitid.dk`.** `GuardedTransport` rejects any
  request to production MitID (`www.mitid.dk`, `mitid.dk`), NemLog-in,
  Unilogin, KMD, Studica, or non-HTTPS URLs before a socket is opened — even if
  a server returns a `pollUrl` or `apiUrl` pointing elsewhere.
- **Strictly opt-in.** Never runs during `cargo test`; requires `MITID_PP_USER_ID`
  from the environment.
- **Zero committed credentials.** No test identities, simulator UUIDs, or
  OAuth client credentials are stored in the repository.
- **Redacted output.** Session IDs, identity UUIDs, authenticator IDs, PINs,
  codes, and authorization codes are redacted from step traces, `Debug` output,
  JSON reports, and error messages.

## MitID pre-production documentation & terms

- Official NemLog-in / Digitaliseringsstyrelsen integration-test documentation
  explicitly provides `https://pp.mitid.dk/test-tool/frontend` (**MitID Test Tool**)
  and its **App Simulator** for creating **fictitious test identities** (never
  real CPR numbers or personal data) and simulating two-factor MitID logins
  without a physical mobile device:
  - <https://www.nemlog-in.dk/integrer-og-administrer-it-systemet/login/dokumentation-og-vejledninger/opret-nye-mitid-testbrugere-i-mitid-test-tool/>
  - <https://www.nemlog-in.dk/integrer-og-administrer-it-systemet/login/dokumentation-og-vejledninger/integrationstest-og-integrationstestmiljo-tekniske-oplysninger/>
- Production MitID Terms and Conditions
  (<https://www.mitid.dk/en-gb/legal/mitid-terms-and-conditions/>) govern
  personal end-user MitID usage; never use a real MitID or real personal data
  with this tool.
- MitID does not publish an official public REST API for the browser
  core-client or simulator backend (the browser widget applies anti-automation
  checks even on `pp.mitid.dk`). Keep probe runs manual/low-frequency and
  strictly against your own fictitious test identities on `pp.mitid.dk`.

## Quick start

1. Create a fictitious test identity at
   `https://pp.mitid.dk/test-tool/frontend/#/create-identity` (click **Autofill**
   then **Create Identity**).
2. Note its **Identity Claim** (`MITID_PP_USER_ID`). For unattended simulator
   auto-approval, also note its **UUID** (`MITID_PP_IDENTITY_ID`) and Code App
   simulator **Authenticator ID** (`MITID_PP_AUTHENTICATOR_ID`).
3. Run the probe:

```bash
# Auto-approve via the pp.mitid.dk Code App Simulator:
MITID_PP_USER_ID=<fictitious-user-id> \
MITID_PP_IDENTITY_ID=<test-identity-uuid> \
MITID_PP_AUTHENTICATOR_ID=<code-app-authenticator-id> \
cargo run -p mitid-pp-probe

# Or approve manually in the MitID Test Tool simulator browser window:
MITID_PP_USER_ID=<fictitious-user-id> \
cargo run -p mitid-pp-probe -- --no-approve

# Or supply a pre-bootstrapped base64 aux blob from another pp.mitid.dk broker:
MITID_PP_USER_ID=<fictitious-user-id> \
MITID_PP_AUX_B64=<base64-aux-json> \
cargo run -p mitid-pp-probe -- --json
```

Pass `--help` for all options and environment variables.
