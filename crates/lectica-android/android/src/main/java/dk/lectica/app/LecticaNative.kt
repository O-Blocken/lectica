package dk.lectica.app

import android.content.Context

/**
 * The Rust side of the app (`liblectica_android.so`, built from `crates/lectica-android`).
 *
 * Loading the library runs Rune's `JNI_OnLoad`. [initialize] must run before anything else in
 * every process: [LecticaActivity] calls it before Rune's view starts, [LecticaSyncJob] before a
 * background sync.
 */
object LecticaNative {
    /** Background sync finished (or failed and will simply run again next period). */
    const val SYNC_DONE = 0

    /** Nothing to sync until the person signs in again: unschedule the job. */
    const val SYNC_STOP = 2

    init {
        System.loadLibrary("lectica_android")
    }

    /** Hands the application context and the app's private files directory to Rust. Idempotent. */
    @JvmStatic
    external fun initialize(context: Context, filesDir: String)

    /** One background sync pass; blocks. Returns [SYNC_DONE] or [SYNC_STOP]. */
    @JvmStatic
    external fun backgroundSync(): Int

    /**
     * The home-screen widget's content as JSON (see `crates/lectica/src/widget.rs`), built from
     * the local cache in the person's language. Blocks briefly; call it off the main thread.
     */
    @JvmStatic
    external fun widgetSnapshot(): String

    /**
     * Whether `LecticaActivity` is in front (resumed) or behind another app (paused), such as the
     * MitID app during sign-in.
     */
    @JvmStatic
    external fun setInFront(inFront: Boolean)

    /** Debug builds only: the on-device integration self-test (absent from release libraries). */
    @JvmStatic
    external fun selfTest(): String
}
