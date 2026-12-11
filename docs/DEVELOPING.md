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
| — | `POST /_fake/microsoft/approve` | Approve the latest pending Entra device-code request. |
| — | `POST /_fake/microsoft/decline` | Decline the latest pending Entra device-code request. |
| — | `POST /_fake/microsoft/block` | Return an AADSTS53003-style Conditional Access refusal. |
| — | `POST /_fake/microsoft/expire` | Expire the latest device code (`expired_token`). |
| — | `POST /_fake/microsoft/rotate-key` | Rotate the served Teams function key to exercise client rediscovery. |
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
   - Serves `AvailableSchools`, `AuthorizationClaims`, `StudentProfileForStudent`, `SessionPlan` (with `startDate`/`endDate` filtering), `EmployeeNames`, `MultipleSchoolHourEntryStartAndEndTimes`, and `RoomDesignations` directly from the anonymised JSON in [`fixtures/`](../fixtures/), requiring a valid `Authorization: Bearer <access-token>` header.
5. **Microsoft Entra + Studica Teams**
   - `POST /{tenant}/oauth2/v2.0/devicecode` and `/token` simulate the device-code grant, authorization-pending/slow-down polls, approval, decline, expiry, AADSTS53003 Conditional Access, refresh-token rotation and invalidated refresh tokens. `/_fake/microsoft/{approve|decline|block|expire|rotate-key}` controls the flow.
   - `/index.html` references an unquoted `main.<hash>.bundle.js` script; the synthetic bundle carries the same `CopyTopic` constant pattern the real function-key scraper extracts. `/api/{StudentOperation|StudentAssignments|CalandersFunction|Topic|StudentStatisticalAnalytics}` serves the corresponding existing `fixtures/teams-*.json` payload after validating a live fake bearer, current `x-functions-key` and `<school-code>` school header (`401` for an invalid bearer, `403` for key/school mismatch).
   - The tests drive the real Entra auth client, runtime key discovery, Teams API client and `TeamsSource` against loopback, including mapped assignments/homework/absence/grades, Microsoft 401 mapping, stale-key rediscovery and auth-control scenarios.

## Wire-shape notes

Sanitised captures sometimes replace redacted JSON objects with plain strings. Where `docs/research/MITID_PROTOCOL.md` notes a string shape from a sanitised capture that disagrees with the public reference clients (`MitID-BrowserClient`, `aula`, `mitid-cli`, `mitid_connect`) and `crates/mitid-auth/src/api.rs`, `fake-studica` follows the reference clients:

- `POST .../init` returns `"srpSalt": {"value": "<hex>"}` (wrapped object, not a bare string).
- `POST .../prove` expects `"flowValueProof": {"value": "<hex>"}` (wrapped object, matching `mitid-auth`).
- `riskdata` is optional on `init-auth`, `init`, `prove`, and `verify`, matching clients that omit empty `riskdata` arrays.

## Running the end-to-end tests

```bash
cargo test -p fake-studica
```

The integration suite in `tools/fake-studica/tests/` drives `mitid_auth::StudicaLogin` (with the real `ReqwestTransport`), `studica_api::auth::OAuthClient`, `studica_api::StudicaClient`, `studica_core::StudicaSource`, the real Teams device-code auth/client and `TeamsSource` against loopback. Teams coverage verifies Entra pending/slow-down/approval, refresh rotation, decline/expiry/Conditional Access, function-key scraping from the synthetic bundle, fixture-backed assignment/homework/absence/grade mapping, a Microsoft `401` becoming `SourceError::MicrosoftUnauthorized`, and a stale-key `403` recovering by rediscovering the bundle key. No Microsoft, Studica or KMD host is contacted by these tests.

# Developer tooling

The Nix dev shell (`nix develop`) provides every tool below. Outside Nix, install them with `cargo install --locked <name>`.

## Tests with `cargo-nextest`

```bash
cargo nextest run --workspace          # every unit and integration test, one process per test
cargo nextest run -p studica-core      # one crate
cargo test --workspace --doc           # doc-tests, which nextest does not run
```

`cargo test --workspace` keeps working and is what CI-style verification (see `AGENTS.md`) runs. [`.config/nextest.toml`](../.config/nextest.toml) flags a test as slow after 30 s and terminates it after two minutes, which matters for the Rune UI tests in `crates/lectica`; `--profile ci` keeps going after the first failure.

## Benchmarks with `divan`

```bash
cargo bench -p studica-core
```

[`crates/studica-core/benches/core.rs`](../crates/studica-core/benches/core.rs) measures the schedule diff (an unchanged and a heavily changed week of 30 lessons), notification coalescing of the resulting events, and saving and loading a week through the SQLite cache (a temporary database file). The data is a synthetic anonymized week, so runs are comparable. Filter by name (`cargo bench -p studica-core -- diff`) and compare the median column before and after a change to a hot path.

## UI tree snapshots with `insta`

`crates/lectica/src/ui/tree_snapshot_tests.rs` snapshots the accessibility tree (role, name, key, value, level and states, with no positions or sizes) of the `week`, `day`, `changes`, `settings` and `phone-day` scenes in English and Arabic (right to left). The demo clock is fixed, so the snapshots ignore layout and styling; they change when the structure or wording of a view does, when a catalog language is added or removed (the `settings` trees list every language), and when the workspace version changes, which the `settings` trees print. A release bump therefore re-accepts `settings_{en,ar}` (see [`RELEASING.md`](RELEASING.md)). The `.snap` files live in `crates/lectica/src/ui/snapshots/` and are committed.

When a UI change fails one of them, inspect and accept the new tree, then commit the updated `.snap` files:

```bash
cargo insta review            # step through each changed snapshot (or: cargo insta accept)
cargo insta test --review -p lectica   # run the tests and review in one go
```

Without `cargo-insta`, `INSTA_UPDATE=always cargo test -p lectica tree_snapshot` rewrites them and `git diff` shows the change.

## Unused dependencies with `cargo-machete`

```bash
cargo machete
```

Reports dependencies that no source file mentions. It is a text search, so macro- or feature-only dependencies show up as false positives; list those in `[package.metadata.cargo-machete] ignored = [...]` of the crate with a comment saying why, and remove real ones after a `cargo check --workspace --all-targets`.

## Binary size with `cargo-bloat`

```bash
cargo bloat --release -p lectica --crates      # size per crate
cargo bloat --release -p lectica -n 30         # the 30 largest functions
```

Use it before and after adding a dependency to the desktop app to see what it costs. The release profile is slow to build, so run it on demand, not in the usual check loop.
## Memory

Measure before changing anything; the numbers below say where memory actually goes.

**Resident memory by phase.** Run the release build in demo mode (`LECTICA_DEMO=1`, which uses a separate demo cache) with throwaway `XDG_CONFIG_HOME`, `XDG_DATA_HOME` and `XDG_CACHE_HOME` directories, and read `/proc/<pid>/smaps_rollup` after each step:

1. `lectica --hidden` (tray only, no window),
2. the window open on the week view,
3. the window closed to the tray.

`Pss_Anon` is memory the process allocated; `Pss_File` is mapped files (the binary, fonts, graphics-driver libraries), which the kernel can reclaim. Group `/proc/<pid>/smaps` by mapping name to see which library holds what. In `--hidden` mode nearly everything resident is the binary's own pages; opening a window maps the Vulkan loader and driver stack (on an NVIDIA machine `libnvidia-*`, LLVM for software Vulkan), which dominates the total. Only one Lectica instance runs at a time, so never launch a second one against a user session; use a nested X server (`Xvfb` plus a window manager and `wmctrl -c` to close) or the headless renderer instead.

**On Windows.** `/proc` does not exist, so read the same three phases from the working set: Task Manager's Details tab with the *Working set (memory)* and *Commit size* columns added, or

```powershell
Get-Process Lectica | Format-Table Id, @{n='WorkingSetMB';e={[int]($_.WS/1MB)}}, @{n='PrivateMB';e={[int]($_.PrivateMemorySize64/1MB)}}
```

The working set is the Windows counterpart of RSS; the private bytes are the part the process owns alone, comparable to summing `Pss_Anon` without the shared driver pages. For the per-library breakdown that `smaps` gives on Linux, open the process in Sysinternals **VMMap** and take a snapshot in each phase: its *Private*, *Image* and *Mapped file* totals separate the memory the process allocated from the Vulkan and font mappings. `heaptrack` is Linux-only; the `dhat` budget tests below are the portable heap measurement and run on Windows with the same block and byte counts. Only one Lectica instance may run at a time on Windows too, so close it from the tray between phases rather than starting a second copy.

**Heap peak and allocation sites.** `nix-shell -p heaptrack --run 'heaptrack lectica --hidden'`, then `heaptrack_print -F stacks.txt --flamegraph-cost-type peak <file>` and group the stacks. SQLite shows up as a few hundred kilobytes of peak heap (about 0.3% of the total in the window-open profile), so tune it only if that changes.

**Allocation budgets.** Two `dhat` tests fail when a hot path allocates more than it should; run them with `--nocapture` to print the current numbers:

```bash
cargo test -p studica-core --test alloc_poll -- --nocapture   # one unchanged poll cycle
cargo test -p lectica alloc_tests -- --nocapture              # week-view rebuild and idle frame
```

`dhat` replaces the global allocator and its counters are process-wide, so the poll test has its own test binary and the view test re-runs itself alone in a child process. When a budget needs raising or lowering, update the constant and the measured numbers in its comment.

**Idle wakeups.** In tray mode the process should sleep. Sample `voluntary_ctxt_switches` per thread in `/proc/<pid>/task/*/status` over a minute: with the window closed the only steady source is the `blocking` thread pool pulled in by `zbus` (Rune's tray, notifications and accessibility), which wakes every 500 ms and never exits; it uses no measurable CPU, and fixing it needs an upstream change.

**Idle wakeups on Windows.** That sampling is not available (no `/proc`, and Task Manager has no context-switch column): read Process Explorer's per-thread *Context Switch Delta* instead. The `dhat` idle-frame budget above is the platform-independent check that an idle frame does no work.
