# rustls-platform-verifier Android component

`CertificateVerifier.kt` is copied from
[rustls-platform-verifier](https://github.com/rustls/rustls-platform-verifier) at tag `v/0.7.1`
(`android/rustls-platform-verifier/src/main/java/org/rustls/platformverifier/`), under the MIT
licence in `LICENSE-MIT` (dual-licensed MIT OR Apache-2.0 upstream).

`reqwest`'s `rustls` feature checks server certificates with `rustls-platform-verifier`, which on
Android calls this class through JNI. The crate publishes it only as a Gradle/Maven artefact, and
Lectica packages its APK without Gradle (`scripts/android.sh`), so the source is compiled in with
the rest of the Kotlin. `BuildConfig.kt` replaces the Gradle-generated flag it reads.

It carries one local change, marked `Lectica patch` in the file. Upstream treats any failed
end-entity revocation check as `Revoked`. Android fails that check with "Certificate does not
specify OCSP responder" for every certificate without an OCSP URL, which since 2025 includes every
Let's Encrypt certificate (`app.studica.dk`'s among them), so no connection to such a server could
succeed. The patch returns `Revoked` only when Android reports
`CertPathValidatorException.BasicReason.REVOKED`; an undetermined status is logged and the
connection goes on. This matches the soft-fail, best-effort revocation policy upstream's comments
describe. Chain building, trust anchors, validity and hostname checks are unchanged.

When `Cargo.lock` moves `rustls-platform-verifier` to a new version, copy the file from the
matching tag again.
