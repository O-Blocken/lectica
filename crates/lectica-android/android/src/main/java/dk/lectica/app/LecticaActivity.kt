package dk.lectica.app

import android.content.pm.ApplicationInfo
import android.os.Bundle
import android.system.Os
import android.util.Log
import dev.rune.RuneActivity

/**
 * The app's only activity: Rune's full-screen host, with Lectica's native side initialised
 * before Rune's view loads the library and starts the UI.
 */
class LecticaActivity : RuneActivity() {
    override fun nativeLibraryName(): String = "lectica_android"

    override fun onCreate(savedInstanceState: Bundle?) {
        val debuggable = (applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE) != 0
        if (debuggable && intent.getBooleanExtra("demo", false)) {
            // Debug builds: the desktop's LECTICA_DEMO=1 demo data and scripted sign-in.
            Os.setenv("LECTICA_DEMO", "1", true)
        }
        LecticaNative.initialize(this, filesDir.absolutePath)
        LecticaPlatform.attach(this)
        super.onCreate(savedInstanceState)
        if (debuggable && intent.getBooleanExtra("selftest", false)) {
            Thread({ Log.i("lectica", "self-test:\n" + LecticaNative.selfTest()) }, "lectica-self-test").start()
        }
    }

    override fun onResume() {
        super.onResume()
        LecticaPlatform.attach(this)
        LecticaNative.setInFront(true)
    }

    override fun onPause() {
        // The MitID app opens on top of this activity; the sign-in waits for it to come back.
        LecticaNative.setInFront(false)
        super.onPause()
    }

    override fun onDestroy() {
        LecticaPlatform.detach(this)
        super.onDestroy()
    }
}
