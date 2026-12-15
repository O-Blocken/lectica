package dk.lectica.app

import android.Manifest
import android.app.Activity
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.ActivityNotFoundException
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import java.lang.ref.WeakReference

/**
 * Android services the Rust side calls through JNI (`crates/lectica/src/android/mod.rs`).
 * Every method is static and safe to call from any thread.
 */
object LecticaPlatform {
    private const val CHANNEL_CHANGES = "schedule-changes"
    private const val PERMISSION_REQUEST = 1

    /** The MitID app on Google Play (Digitaliseringsstyrelsen). Listed under `<queries>`. */
    private const val MITID_PACKAGE = "dk.mitid.app.android"

    /** [openMitIdApp] results, mirrored by `MitIdLaunch` in `crates/lectica/src/android/mod.rs`. */
    const val MITID_OPENED = 0
    const val MITID_STORE = 1
    const val MITID_FAILED = 2

    @Volatile
    private var activity: WeakReference<Activity>? = null

    internal fun attach(activity: Activity) {
        this.activity = WeakReference(activity)
    }

    internal fun detach(activity: Activity) {
        if (this.activity?.get() === activity) {
            this.activity = null
        }
    }

    /**
     * Posts a notification, replacing any earlier one with the same [tag]. Returns false when
     * notifications are switched off or (Android 13+) not permitted.
     */
    @JvmStatic
    fun notify(context: Context, tag: String, title: String, body: String): Boolean {
        val manager = context.getSystemService(NotificationManager::class.java) ?: return false
        if (Build.VERSION.SDK_INT >= 33 &&
            context.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) !=
            PackageManager.PERMISSION_GRANTED
        ) {
            return false
        }
        if (!manager.areNotificationsEnabled()) {
            return false
        }
        ensureChannel(context, manager)
        val open = Intent(context, LecticaActivity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
        val pending = PendingIntent.getActivity(
            context,
            0,
            open,
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val notification = Notification.Builder(context, CHANNEL_CHANGES)
            .setSmallIcon(smallIcon(context))
            .setContentTitle(title)
            .setContentText(body)
            .setStyle(Notification.BigTextStyle().bigText(body))
            .setCategory(Notification.CATEGORY_EVENT)
            .setContentIntent(pending)
            .setAutoCancel(true)
            .build()
        manager.notify(tag, 0, notification)
        return true
    }

    /** Shows Android 13's notification permission prompt once, if it is still undecided. */
    @JvmStatic
    fun requestNotificationPermission() {
        if (Build.VERSION.SDK_INT < 33) return
        val current = activity?.get() ?: return
        current.runOnUiThread {
            if (current.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) !=
                PackageManager.PERMISSION_GRANTED
            ) {
                current.requestPermissions(
                    arrayOf(Manifest.permission.POST_NOTIFICATIONS),
                    PERMISSION_REQUEST,
                )
            }
        }
    }

    /**
     * Brings the MitID app to the front, where a pending sign-in request waits. With
     * [appSwitchUrl] (MitID's `https://appswitch.mitid.dk/?ticket=...` link) the app opens on
     * that request as a same-device sign-in and skips its QR scan. When the app is not installed,
     * opens its store page instead (Play Store, or the web listing without one).
     */
    @JvmStatic
    fun openMitIdApp(context: Context, appSwitchUrl: String?): Int {
        val launcher = activity?.get()
        val from: Context = launcher ?: context
        val newTask = if (launcher == null) Intent.FLAG_ACTIVITY_NEW_TASK else 0
        if (appSwitchUrl != null) {
            val appSwitch = Intent(Intent.ACTION_VIEW, Uri.parse(appSwitchUrl))
                .setPackage(MITID_PACKAGE)
                .addFlags(newTask)
            if (start(from, appSwitch)) return MITID_OPENED
        }
        context.packageManager.getLaunchIntentForPackage(MITID_PACKAGE)?.let { intent ->
            return if (start(from, intent.addFlags(newTask))) MITID_OPENED else MITID_FAILED
        }
        val store = listOf(
            "market://details?id=$MITID_PACKAGE",
            "https://play.google.com/store/apps/details?id=$MITID_PACKAGE",
        )
        for (uri in store) {
            if (start(from, Intent(Intent.ACTION_VIEW, Uri.parse(uri)).addFlags(newTask))) {
                return MITID_STORE
            }
        }
        return MITID_FAILED
    }

    /**
     * Brings Lectica back in front once MitID has approved a sign-in, so the person does not have
     * to leave the MitID app by hand. [openMitIdApp] starts MitID inside Lectica's task, on top of
     * the (`singleTask`) activity; relaunching that activity with `CLEAR_TOP` closes the MitID
     * screen above it. Returns false when Android refused the start.
     */
    @JvmStatic
    fun returnFromMitIdApp(context: Context): Boolean {
        val launcher = activity?.get()
        val from: Context = launcher ?: context
        val intent = Intent(from, LecticaActivity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
        if (launcher == null) intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        return start(from, intent)
    }

    private fun start(from: Context, intent: Intent): Boolean = try {
        from.startActivity(intent)
        true
    } catch (_: ActivityNotFoundException) {
        false
    } catch (_: SecurityException) {
        false
    }

    /** Schedules or cancels [LecticaSyncJob]. */
    @JvmStatic
    fun setBackgroundSync(context: Context, enabled: Boolean) {
        if (enabled) LecticaSyncJob.schedule(context) else LecticaSyncJob.cancel(context)
    }

    /** Redraws every home-screen widget with the latest cached schedule (asynchronously). */
    @JvmStatic
    fun updateWidgets(context: Context) {
        LecticaWidget.refreshAll(context)
    }

    private fun ensureChannel(context: Context, manager: NotificationManager) {
        val channel = NotificationChannel(
            CHANNEL_CHANGES,
            string(context, "channel_changes", "Schedule changes"),
            NotificationManager.IMPORTANCE_DEFAULT,
        )
        channel.description = string(context, "channel_changes_desc", "")
        // Re-creating an existing channel only updates its name and description.
        manager.createNotificationChannel(channel)
    }

    private fun smallIcon(context: Context): Int {
        val id = context.resources.getIdentifier("ic_stat_lectica", "drawable", context.packageName)
        return if (id != 0) id else context.applicationInfo.icon
    }

    // The APK is linked without a generated R class, so resources are looked up by name.
    private fun string(context: Context, name: String, fallback: String): String {
        val id = context.resources.getIdentifier(name, "string", context.packageName)
        return if (id != 0) context.getString(id) else fallback
    }
}
