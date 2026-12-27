# Dependencies & Supply-Chain Audit

Last audited: **2026-12-07** against RustSec `advisory-db` (1,626 advisories) using `cargo-deny 0.22.3` and `cargo-audit 0.23.0`.

Policy is enforced by [`deny.toml`](../deny.toml) at the workspace root.

## Licence policy and per-crate summary

- **Workspace app crates (`lectica`, `lectica-mcp`, `studica-core`, and currently `mitid-auth`)** are licensed under **GPL-3.0-only**. Every dependency in the workspace graph must be GPL-3.0-compatible.
- **`studica-api`** is licensed under **MIT** and intended to stay standalone and publishable. Its own dependency closure must contain **no copyleft** (no GPL, LGPL-only, or MPL-2.0).

Counts below come from `cargo deny --locked ... list -f json -l crate` across all target platforms (excluding dev-dependencies for per-crate rows, plus the full workspace including dev-dependencies).

| Crate | Crate licence | Normal dep closure | Copyleft in closure | Notable non-MIT/Apache-2.0 licences |
| --- | --- | --- | --- | --- |
| `studica-api` | `MIT` | 179 crates (182 with dev-deps) | **None** | `Unicode-3.0` (18 ICU4X crates via `idna`/`url`), `CDLA-Permissive-2.0` (`webpki-root-certs`), `ISC` (`rustls-webpki`, `untrusted`, `aws-lc-rs`/`aws-lc-sys`), `BSD-3-Clause` (`subtle`, `encoding_rs`), `BSL-1.0` (`ryu`, dual with Apache-2.0), `Unlicense` (dual with MIT), `CC0-1.0`/`MIT-0` (`dunce`, dual with Apache-2.0). `r-efi` is `MIT OR Apache-2.0 OR LGPL-2.1-or-later` and is satisfied under MIT/Apache-2.0. |
| `mitid-auth` | `GPL-3.0-only` | 191 crates | **None** (other than `mitid-auth` itself) | Same permissive set as `studica-api` (shares `reqwest`/`rustls`/`url`). |
| `studica-core` | `GPL-3.0-only` | 190 crates | **None** (other than `studica-core` itself) | Same permissive set as `studica-api`, plus `Zlib` (`foldhash` via `hashbrown`) and `MIT` (`rusqlite` / `libsqlite3-sys`, bundled SQLite is public domain). |
| `lectica-mcp` | `GPL-3.0-only` | 230 crates | **MPL-2.0** (`option-ext` via `directories`, file-level weak copyleft, GPL-3.0-compatible) | Same as `studica-core`; `rmcp` and `schemars` add only permissive licences. |
| `lectica` | `GPL-3.0-only` | 571 crates (572 workspace total) | **MPL-2.0** (16 crates, file-level weak copyleft, GPL-3.0-compatible per MPL-2.0 §3.3) | `Unicode-3.0` (22 ICU4X crates), `MPL-2.0` (`option-ext` via `directories`, plus `opuscule`, `spellbook`, and 13 `symphonia*` crates via Rune), `Zlib` (`foldhash`, `slotmap`), `BSD-2-Clause` (`arrayref`), `BSD-3-Clause` (`tiny-skia*`, `rune-tiny-skia-path`, `subtle`), `BSL-1.0` (`clipboard-win`, `error-code`), `Apache-2.0 WITH LLVM-exception` (`ar_archive_writer`), `ISC` (`libloading`, `rustls-webpki`, `untrusted`), `CDLA-Permissive-2.0` (`webpki-root-certs`). |

### Notes on unusual licences

- **`Unicode-3.0`** — Permissive licence used by the ICU4X crates (`icu_*`, `zerovec`, `yoke`, `litemap`, `tinystr`, `writeable`, `zerofrom`, `zerotrie`, `potential_utf`) pulled in by `url`/`idna` and Rune's text engine. Compatible with both MIT and GPL-3.0.
- **`Zlib`** — Permissive licence (`foldhash`, `slotmap`, and one option on several graphics/compression crates). Compatible with both MIT and GPL-3.0.
- **`CDLA-Permissive-2.0`** — Permissive data licence used by `webpki-root-certs` (Mozilla's root CA store for `rustls`). Compatible with both MIT and GPL-3.0.
- **`MPL-2.0`** — Weak, file-level copyleft, explicitly compatible with GPL-3.0 (MPL-2.0 §3.3). Appears only in `lectica` (`directories -> dirs-sys -> option-ext`, `rune -> rune-media -> opuscule / symphonia*`, `rune -> rune-spell -> spellbook`). Never allowed in `studica-api`.
- **TLS / crypto (`aws-lc-rs`, `aws-lc-sys`, `ring`)** — `reqwest` uses `rustls` with `aws-lc-rs 1.19.0` (`ISC AND (Apache-2.0 OR ISC)`) and `aws-lc-sys 0.47.0` (`ISC AND (Apache-2.0 OR ISC) AND Apache-2.0 AND MIT AND BSD-3-Clause AND (Apache-2.0 OR ISC OR MIT) AND (Apache-2.0 OR ISC OR MIT-0)`). Neither carries the GPL-incompatible OpenSSL licence. `ring` appears in `Cargo.lock` only as an unactivated entry and is not in the resolved dependency graph (`cargo tree --workspace --target all -i ring` is empty).

## Advisory status

Running `cargo audit --deny warnings` and `cargo deny --locked --workspace check advisories` against the fresh RustSec database found **2 active security vulnerabilities** (both in `serde_json 1.0.156`, fixed in `1.0.157`) and **4 unmaintained notices** (all Linux-only transitive dependencies of the pinned Rune revision).

| Advisory | Crate & version | Kind | Pulled in by | Reachable? | Status & fix |
| --- | --- | --- | --- | --- | --- |
| [RUSTSEC-2026-0649](https://rustsec.org/advisories/RUSTSEC-2026-0649) | `serde_json 1.0.156` | Vulnerability (improper JSON validation when deserializing `RawValue` from `Map`) | All 4 workspace crates directly (`[workspace.dependencies]`), plus `reqwest`, `cookie_store`, `rune*`, `wiremock` | **No** — `serde_json::value::RawValue` is not used anywhere in `crates/`. | **Not ignored** in `deny.toml` (`cargo deny check` fails until updated). Fix: `cargo update -p serde_json` (`>= 1.0.157`). |
| [RUSTSEC-2026-0650](https://rustsec.org/advisories/RUSTSEC-2026-0650) | `serde_json 1.0.156` | Vulnerability (DoS: stack overflow when parsing untrusted input into `serde_json::Value`) | All 4 workspace crates directly (`[workspace.dependencies]`), plus `reqwest`, `cookie_store`, `rune*`, `wiremock` | **Yes, in `mitid-auth`** — `crates/mitid-auth/src/studica.rs` (`parse_initialize`) parses remote HTTP response bytes from NemLog-in into `serde_json::Value` (and `crates/mitid-auth/src/fuzzing.rs` exercises it). `studica-api` and `studica-core` deserialize into typed structs, not `Value`. Impact is limited to client process crash if an upstream response is malicious. | **Not ignored** in `deny.toml` (`cargo deny check` fails until updated). Fix: `cargo update -p serde_json` (`>= 1.0.157`). |
| [RUSTSEC-2026-0192](https://rustsec.org/advisories/RUSTSEC-2026-0192) | `ttf-parser 0.25.1` | Unmaintained (informational, no CVE) | `lectica` only (`rune -> winit -> sctk-adwaita -> ab_glyph -> owned_ttf_parser -> ttf-parser`) | Linux Wayland only, when `sctk-adwaita` renders client-side window decorations using local system fonts. | **Ignored** in `deny.toml` with review date `2027-06-07`. Upstream `sctk-adwaita`/`ab_glyph` must migrate to `skrifa`; revisit on the next Rune bump. |
| [RUSTSEC-2026-0370](https://rustsec.org/advisories/RUSTSEC-2026-0370) | `zvariant 5.15.1` | Unmaintained (merged into `zbus 6.0.0`, no CVE) | `lectica` only (`rune`, `rune-notify`, `accesskit_unix`, `accesskit_atspi_common`, `atspi` via `zbus 5.19.0`) | Linux only (D-Bus IPC for tray, notifications, Secret Service, AT-SPI). | **Ignored** in `deny.toml` with review date `2027-06-07`. Wait for Rune and `accesskit_unix`/`atspi` to move to `zbus 6.x`. |
| [RUSTSEC-2026-0371](https://rustsec.org/advisories/RUSTSEC-2026-0371) | `zbus_names 4.3.5` | Unmaintained (merged into `zbus 6.0.0`, no CVE) | `lectica` only (same `zbus 5.19.0` / `atspi` chain as `zvariant`) | Linux only (D-Bus IPC). | **Ignored** in `deny.toml` with review date `2027-06-07`. Same as `RUSTSEC-2026-0370`. |
| [RUSTSEC-2026-0372](https://rustsec.org/advisories/RUSTSEC-2026-0372) | `zvariant_derive 5.15.1` | Unmaintained (merged into `zbus 6.0.0`, no CVE) | `lectica` only (proc-macro of `zvariant 5.15.1`) | Linux build-time only (proc-macro). | **Ignored** in `deny.toml` with review date `2027-06-07`. Same as `RUSTSEC-2026-0370`. |

## Git dependencies and Rune pin check

- `[sources]` in `deny.toml` allows only `https://github.com/rust-lang/crates.io-index` and `https://github.com/anomalyco/rune`.
- Every git entry in `Cargo.toml` (`rune`, `rune-notify`, and all nine `[patch.crates-io]` entries) and every `git+` entry in `Cargo.lock` resolves to the single repository `https://github.com/anomalyco/rune` at the pinned revision `e50348f786894b39de972d4ec764f1bd98213831`.
- Verified with Rune's own `scripts/check_rune_pins.py` (at the same rev) against our `Cargo.toml`, `Cargo.lock`, and Rune's root `Cargo.toml`: **`Rune pins agree`**.

## Duplicate versions

`cargo deny check bans` warns on **30** duplicate crate versions across the full workspace (only **1** in `studica-api`'s normal closure: `syn` 2.0.119 and 3.0.10). Almost all duplicates come from transitive dependencies of Rune across OS backends (`windows-sys` ×5, `windows-targets` / `windows_*` ×2, `hashbrown` ×3, `redox_syscall` ×3, `objc2*` ×2, `thiserror` 1.x/2.x, `tiny-skia` 0.11/0.12, `rustix` 0.38/1.1, `bitflags` 1.3/2.13, `foldhash` 0.1/0.2, `miniz_oxide` 0.8/0.9, `jni` 0.21/0.22). None are caused by mismatched workspace declarations; `multiple-versions` is kept at `"warn"` in `deny.toml` so new duplicates remain visible without blocking builds on upstream Rune dependencies.

## Development-only tooling crates

Added from the blessed.rs / awesome-rust review (issue 18). They are `[dev-dependencies]` only, so none of them reaches a shipped binary or `studica-api`'s dependency closure (checked with `cargo deny --manifest-path crates/studica-api/Cargo.toml --exclude-dev list`).

| Crate | Used by | Licence | Purpose |
| --- | --- | --- | --- |
| `divan` | `studica-core` (`benches/core.rs`) | `MIT OR Apache-2.0` | Benchmarks for diff, coalescing and cache loads |
| `insta` | `lectica` (`src/ui/tree_snapshot_tests.rs`) | `Apache-2.0` | Accessibility-tree snapshot tests |

`tempfile` (already a workspace dependency of `lectica`) is now also a `studica-core` dev-dependency, for the benchmark database. The command-line tools (`cargo-nextest`, `cargo-machete`, `cargo-bloat`, `cargo-insta`) are provided by the Nix dev shell and are not part of the dependency graph. `cargo-machete` removed `tracing` from `fake-studica` and `reqwest` from `mitid-pp-probe`, neither of which used it.

## How to re-run the audit

Install `cargo-deny` and `cargo-audit` (or download their prebuilt binaries from GitHub releases):

```bash
cargo install --locked cargo-deny cargo-audit
```

Run the full workspace checks (use `--locked` so `Cargo.lock` is never modified):

```bash
# Advisories, licences, duplicate-version warnings, and allowed sources
cargo deny --locked --workspace check

# Independent RustSec advisory check
cargo audit --deny warnings
```

Verify `studica-api`'s MIT closure contains no copyleft (confirm neither `GPL-*`, `LGPL-*` alone, nor `MPL-2.0` appears in the output):

```bash
cargo deny --locked --manifest-path crates/studica-api/Cargo.toml --exclude-dev list -l license
cargo deny --locked --manifest-path crates/studica-api/Cargo.toml --exclude-dev check licenses bans sources
cargo tree --locked -p studica-api -e normal
```

Verify the Rune git pin against Rune's `scripts/check_rune_pins.py` (fetch both files from `https://github.com/anomalyco/rune` at the pinned rev in `Cargo.toml`):

```bash
python3 check_rune_pins.py --rune-manifest rune_Cargo.toml --manifest Cargo.toml --lock Cargo.lock
```

## Recommended `Cargo.toml` / `Cargo.lock` changes

1. **Patch `serde_json` to `>= 1.0.157` (high priority):**
   - Run `cargo update -p serde_json` to resolve both `RUSTSEC-2026-0649` and `RUSTSEC-2026-0650` in `Cargo.lock`.
   - Optionally tighten the workspace floor in `Cargo.toml` from `serde_json = "1.0"` to `serde_json = "1.0.157"` so downstream consumers of `studica-api` cannot resolve a vulnerable `serde_json`.
   - Once `Cargo.lock` has `serde_json >= 1.0.157`, `cargo deny --locked --workspace check` will pass with zero errors.
2. **Revisit the four ignored unmaintained advisories on the next Rune bump (by 2027-06-07):**
   - Check whether the newer Rune revision upgrades `zbus` to `6.x` (clearing `RUSTSEC-2026-0370`, `RUSTSEC-2026-0371`, `RUSTSEC-2026-0372`) and drops `ttf-parser` via `sctk-adwaita`/`ab_glyph` (clearing `RUSTSEC-2026-0192`). Remove any resolved IDs from `deny.toml`.
3. **Keep `ring` out of `reqwest`/`rustls` features:**
   - Continue using `reqwest`'s default `rustls` (`aws-lc-rs`) backend rather than enabling `rustls-tls-webpki-roots` with `ring`, keeping the TLS stack free of OpenSSL-derived licence terms.
