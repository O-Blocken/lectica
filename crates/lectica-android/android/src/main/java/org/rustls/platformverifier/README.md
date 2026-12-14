# rustls-platform-verifier Android component

`CertificateVerifier.kt` is copied from
[rustls-platform-verifier](https://github.com/rustls/rustls-platform-verifier) at tag `v/0.7.1`
(`android/rustls-platform-verifier/src/main/java/org/rustls/platformverifier/`), under the MIT
licence in `LICENSE-MIT` (dual-licensed MIT OR Apache-2.0 upstream).

`reqwest`'s `rustls` feature checks server certificates with `rustls-platform-verifier`, which on
Android calls this class through JNI. The crate publishes it only as a Gradle/Maven artefact, and
Lectica packages its APK without Gradle (`scripts/android.sh`), so the source is compiled in with
the rest of the Kotlin. `BuildConfig.kt` replaces the Gradle-generated flag it reads.

It carries two local changes, both marked `Lectica patch` in the file, to the end-entity
revocation check. Android fails an OCSP check with "Certificate does not specify OCSP responder"
(reason `UNSPECIFIED`) for every certificate without an OCSP URL, which since 2025 includes every
Let's Encrypt certificate (`app.studica.dk`'s and `broker.unilogin.dk`'s among them).

1. Upstream treats any failed revocation check as `Revoked`. The patch logs a warning and continues
   only for `CertPathValidatorException.BasicReason.UNDETERMINED_REVOCATION_STATUS`. It returns
   `Revoked` for `BasicReason.REVOKED` and `UnknownCert` for every other reason.
2. Upstream checks OCSP first and falls back to the CRL. When that CRL cannot be fetched (a soft
   failure; the app also does not permit cleartext HTTP, which CRL distribution points use), Android
   rethrows the hard OCSP error, so the connection failed. Without a stapled OCSP response the patch
   sets `PREFER_CRLS`: the CRL is checked first, OCSP is the fallback, and when both fail the error
   rethrown is the CRL's `UNDETERMINED_REVOCATION_STATUS`, a soft failure under change 1. A
   reachable CRL that lists the certificate still returns `Revoked`, and a stapled response keeps
   upstream's OCSP-first order.

Chain building, trust anchors, validity and hostname checks are unchanged.

When `Cargo.lock` moves `rustls-platform-verifier` to a new version, copy the file from the
matching tag again.
