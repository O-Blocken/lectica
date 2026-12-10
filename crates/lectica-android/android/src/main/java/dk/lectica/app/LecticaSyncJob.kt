package dk.lectica.app

import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context

/**
 * The periodic background schedule sync. Android runs it about every 30 minutes when a network
 * is available, also after a reboot, and possibly in a process without the UI. Each run is one
 * Rust sync pass ([LecticaNative.backgroundSync]) on its own thread.
 */
class LecticaSyncJob : JobService() {
    override fun onStartJob(params: JobParameters): Boolean {
        val context = applicationContext
        Thread({
            var result = LecticaNative.SYNC_DONE
            try {
                LecticaNative.initialize(context, context.filesDir.absolutePath)
                result = LecticaNative.backgroundSync()
            } finally {
                // The cache moved on, or the session ended: bring the widget along either way.
                LecticaWidget.refreshNow(context)
                if (result == LecticaNative.SYNC_STOP) {
                    cancel(context)
                }
                jobFinished(params, false)
            }
        }, "lectica-sync").start()
        return true
    }

    // The pass in flight finishes on its own; the next period runs as usual.
    override fun onStopJob(params: JobParameters): Boolean = false

    companion object {
        private const val JOB_ID = 0x4c45 // "LE"
        private const val PERIOD_MS = 30L * 60L * 1000L
        private const val FLEX_MS = 10L * 60L * 1000L

        fun schedule(context: Context) {
            val scheduler = context.getSystemService(JobScheduler::class.java) ?: return
            if (scheduler.getPendingJob(JOB_ID) != null) return
            val job = JobInfo.Builder(JOB_ID, ComponentName(context, LecticaSyncJob::class.java))
                .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
                .setPeriodic(PERIOD_MS, FLEX_MS)
                .setPersisted(true)
                .build()
            scheduler.schedule(job)
        }

        fun cancel(context: Context) {
            context.getSystemService(JobScheduler::class.java)?.cancel(JOB_ID)
        }
    }
}
