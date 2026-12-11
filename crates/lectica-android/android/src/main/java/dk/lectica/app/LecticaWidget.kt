package dk.lectica.app

import android.app.AlarmManager
import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.res.Configuration
import android.os.Build
import android.text.SpannableString
import android.text.Spanned
import android.text.style.StrikethroughSpan
import android.util.Log
import android.widget.RemoteViews
import org.json.JSONObject
import java.util.concurrent.Executors

/**
 * The home-screen schedule widget. It draws what Rust hands over and decides nothing about
 * lessons: [LecticaNative.widgetSnapshot] returns the translated, ready-to-show content (the
 * current or next lesson, the rest of today, change statuses, the language's reading direction)
 * and the instant it next changes.
 *
 * It redraws
 *  - when Rust reports new schedule data, a session change or new settings
 *    ([LecticaPlatform.updateWidgets]),
 *  - at the next lesson boundary, through an inexact [AlarmManager] alarm (no exact-alarm
 *    permission; Android may delay it a few minutes) that comes back to [onReceive],
 *  - when the widget is added or resized, and on the system's 30-minute update as a safety net.
 *
 * Resources are looked up by name: the APK is linked without a generated `R` class.
 */
class LecticaWidget : AppWidgetProvider() {
    override fun onUpdate(context: Context, manager: AppWidgetManager, appWidgetIds: IntArray) {
        refreshAsync(context)
    }

    override fun onAppWidgetOptionsChanged(
        context: Context,
        manager: AppWidgetManager,
        appWidgetId: Int,
        newOptions: android.os.Bundle,
    ) {
        refreshAsync(context)
    }

    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action == ACTION_TICK) {
            refreshAsync(context)
        } else {
            super.onReceive(context, intent)
        }
    }

    override fun onDisabled(context: Context) {
        cancelAlarm(context)
    }

    private fun refreshAsync(context: Context) {
        val pending = goAsync()
        val app = context.applicationContext
        worker.execute {
            try {
                render(app)
            } finally {
                pending.finish()
            }
        }
    }

    companion object {
        private const val TAG = "lectica"
        private const val ACTION_TICK = "dk.lectica.app.WIDGET_TICK"
        private const val ALARM_SLACK_MS = 1_000L

        /** Height budget, in dp, for the header and the headline lesson, and per extra row. */
        // At representative launcher heights: 2 cells (110 dp) fit 1 row,
        // 3 (180 dp) fit 4, and 4 (250 dp) fit 8 before the 4-row cap.
        private const val BASE_HEIGHT_DP = 88
        private const val ROW_HEIGHT_DP = 20
        private const val MAX_ROWS = 4

        private val worker = Executors.newSingleThreadExecutor { task ->
            Thread(task, "lectica-widget")
        }

        /** Redraws every widget on a worker thread; safe from any thread. */
        @JvmStatic
        fun refreshAll(context: Context) {
            val app = context.applicationContext
            worker.execute { render(app) }
        }

        private fun render(context: Context) {
            try {
                val manager = AppWidgetManager.getInstance(context)
                val ids = manager.getAppWidgetIds(ComponentName(context, LecticaWidget::class.java))
                if (ids.isEmpty()) {
                    cancelAlarm(context)
                    return
                }
                LecticaNative.initialize(context, context.filesDir.absolutePath)
                val snapshot = JSONObject(LecticaNative.widgetSnapshot())
                for (id in ids) {
                    val options = manager.getAppWidgetOptions(id)
                    val heightDp = options.getInt(AppWidgetManager.OPTION_APPWIDGET_MIN_HEIGHT, 110)
                    manager.updateAppWidget(id, views(context, snapshot, heightDp))
                }
                scheduleAlarm(context, snapshot.optLong("next_update_ms", 0L))
            } catch (error: Throwable) {
                Log.w(TAG, "widget update failed", error)
            }
        }

        private fun views(context: Context, snapshot: JSONObject, heightDp: Int): RemoteViews {
            val rtl = snapshot.optBoolean("rtl")
            val views = RemoteViews(context.packageName, layout(context, if (rtl) "widget_rtl" else "widget_ltr"))
            views.setOnClickPendingIntent(id(context, "widget_root"), open(context))

            val message = snapshot.optString("message")
            val headline = snapshot.optJSONObject("headline")
            val rest = snapshot.optJSONArray("rest")
            val prompt = snapshot.optString("content") == "prompt"

            text(context, views, "label", snapshot.optString("label"))
            val changes = snapshot.optString("changes")
            show(context, views, "badge", changes.isNotEmpty())
            text(context, views, "badge", changes)

            show(context, views, "message", message.isNotEmpty())
            text(context, views, "message", message)

            show(context, views, "headline", headline != null)
            if (headline != null) {
                text(context, views, "subject", subject(headline))
                text(context, views, "time", headline.optString("time"))
                text(context, views, "room", headline.optString("room"))
                status(context, views, "status", headline)
            }

            val capacity = if (prompt) {
                0
            } else {
                ((heightDp - BASE_HEIGHT_DP) / ROW_HEIGHT_DP).coerceIn(0, MAX_ROWS)
            }
            val available = rest?.length() ?: 0
            val shown = minOf(available, capacity)
            show(context, views, "rest", shown > 0)
            for (n in 1..MAX_ROWS) {
                val row = if (n <= shown) rest?.optJSONObject(n - 1) else null
                show(context, views, "row$n", row != null)
                if (row != null) {
                    text(context, views, "row${n}_time", row.optString("time"))
                    text(context, views, "row${n}_subject", subject(row))
                    status(context, views, "row${n}_status", row)
                }
            }
            val hidden = snapshot.optInt("rest_total", available) - shown
            show(context, views, "more", shown > 0 && hidden > 0)
            if (hidden > 0) text(context, views, "more", "+$hidden")
            return views
        }

        /** The subject, struck through when the lesson is cancelled. */
        private fun subject(row: JSONObject): CharSequence {
            val subject = row.optString("subject")
            if (row.optString("status") != "cancelled") return subject
            return SpannableString(subject).apply {
                setSpan(StrikethroughSpan(), 0, length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
            }
        }

        /** The status chip: tinted pill and text colour per kind of change, hidden when normal. */
        private fun status(context: Context, views: RemoteViews, name: String, row: JSONObject) {
            val view = id(context, name)
            val (chip, color) = when (row.optString("status")) {
                "cancelled" -> "widget_chip_cancelled" to "widget_cancelled"
                "new" -> "widget_chip_new" to "widget_new"
                "moved" -> "widget_chip_moved" to "widget_moved"
                "room_changed" -> "widget_chip_changed" to "widget_changed"
                else -> null to null
            }
            val label = row.optString("status_text")
            if (chip == null || color == null || label.isEmpty()) {
                views.setViewVisibility(view, android.view.View.GONE)
                return
            }
            views.setViewVisibility(view, android.view.View.VISIBLE)
            views.setTextViewText(view, label)
            views.setInt(view, "setBackgroundResource", drawable(context, chip))
            val current = context.getColor(resource(context, color, "color"))
            if (Build.VERSION.SDK_INT >= 31) {
                // Both variants travel with the views, so a theme switch needs no redraw.
                val light = themedColor(context, color, Configuration.UI_MODE_NIGHT_NO) ?: current
                val dark = themedColor(context, color, Configuration.UI_MODE_NIGHT_YES) ?: current
                views.setColorInt(view, "setTextColor", light, dark)
            } else {
                views.setTextColor(view, current)
            }
        }

        /** Resolves a colour in an explicit day or night configuration. */
        private fun themedColor(context: Context, name: String, nightMode: Int): Int? {
            val config = Configuration(context.resources.configuration)
            config.uiMode = (config.uiMode and Configuration.UI_MODE_NIGHT_MASK.inv()) or nightMode
            return try {
                context.createConfigurationContext(config).getColor(resource(context, name, "color"))
            } catch (_: Exception) {
                null
            }
        }

        private fun text(context: Context, views: RemoteViews, name: String, value: CharSequence) {
            views.setTextViewText(id(context, name), value)
        }

        private fun show(context: Context, views: RemoteViews, name: String, visible: Boolean) {
            views.setViewVisibility(
                id(context, name),
                if (visible) android.view.View.VISIBLE else android.view.View.GONE,
            )
        }

        private fun open(context: Context): PendingIntent {
            val intent = Intent(context, LecticaActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
            return PendingIntent.getActivity(
                context,
                1,
                intent,
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
            )
        }

        private fun tick(context: Context): PendingIntent {
            val intent = Intent(context, LecticaWidget::class.java).setAction(ACTION_TICK)
            return PendingIntent.getBroadcast(
                context,
                2,
                intent,
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
            )
        }

        /** One inexact alarm for the next lesson boundary (or the new day), replacing the last. */
        private fun scheduleAlarm(context: Context, atMillis: Long) {
            val alarms = context.getSystemService(AlarmManager::class.java) ?: return
            if (atMillis <= 0L) {
                alarms.cancel(tick(context))
                return
            }
            alarms.set(AlarmManager.RTC, atMillis + ALARM_SLACK_MS, tick(context))
        }

        private fun cancelAlarm(context: Context) {
            context.getSystemService(AlarmManager::class.java)?.cancel(tick(context))
        }

        // The APK is linked without a generated R class, so resources are looked up by name.
        private fun resource(context: Context, name: String, type: String): Int =
            context.resources.getIdentifier(name, type, context.packageName)

        private fun id(context: Context, name: String): Int = resource(context, name, "id")

        private fun layout(context: Context, name: String): Int = resource(context, name, "layout")

        private fun drawable(context: Context, name: String): Int = resource(context, name, "drawable")
    }
}
