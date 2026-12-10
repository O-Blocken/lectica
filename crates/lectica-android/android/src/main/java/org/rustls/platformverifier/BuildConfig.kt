package org.rustls.platformverifier

/**
 * Stand-in for the Gradle-generated `BuildConfig` the upstream component reads: Lectica builds
 * its APK without Gradle, and never in the verifier's test configuration.
 */
internal object BuildConfig {
    const val TEST = false
}
