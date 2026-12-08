package com.llmstats.android.sync

import android.content.Context
import androidx.work.Constraints
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.ExistingWorkPolicy
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import com.llmstats.android.container
import java.util.concurrent.TimeUnit

/**
 * Schedules quota sync.
 *
 * Two kinds only:
 *  - a periodic request at the user's interval (WorkManager's floor is 15 min and
 *    the platform defers runs in Doze, which is exactly right for a quota badge);
 *  - one-time expedited requests for things the user just did — open the app, tap
 *    Refresh. Those must not wait for the next window.
 *
 * There is no foreground service, deliberately: `dataSync` services are capped at
 * 6 h per 24 h on Android 15+ and cannot be started from boot at all, and a
 * `specialUse` service would need Play review for what is a low-importance
 * notification. See docs/android-app-plan.md §2.
 */
object SyncScheduler {

    internal const val PERIODIC_NAME = "quota-sync-periodic"
    internal const val ONETIME_NAME = "quota-sync-immediate"

    private val constraints: Constraints
        get() = Constraints.Builder()
            .setRequiredNetworkType(NetworkType.CONNECTED)
            .build()

    /** Idempotent: keeps the existing schedule unless the interval changed. */
    fun ensurePeriodic(context: Context) {
        val settings = context.container.settings
        val minutes = settings.intervalMinutes.toLong()
        val unchanged = settings.current.appliedIntervalMinutes == settings.intervalMinutes

        val request = PeriodicWorkRequestBuilder<SyncWorker>(
            // (interval, unit, flexInterval, flexUnit): run in the last part of
            // each window so the badge is fresh when the phone is unlocked rather
            // than at a random point overnight. Flex must be < interval.
            minutes,
            TimeUnit.MINUTES,
            min(10, maxOf(1, minutes - 1)),
            TimeUnit.MINUTES,
        )
            .setConstraints(constraints)
            .setBackoffCriteria(
                androidx.work.BackoffPolicy.EXPONENTIAL,
                30,
                TimeUnit.SECONDS,
            )
            .build()

        WorkManager.getInstance(context).enqueueUniquePeriodicWork(
            PERIODIC_NAME,
            // KEEP preserves the existing period; UPDATE is used only when the
            // user actually changed the interval.
            if (unchanged) ExistingPeriodicWorkPolicy.KEEP else ExistingPeriodicWorkPolicy.UPDATE,
            request,
        )

        if (!unchanged) {
            settings.update { it.copy(appliedIntervalMinutes = settings.intervalMinutes) }
        }
    }

    /** Immediate sync for user actions. Safe to call from any thread. */
    fun syncNow(context: Context) {
        val request = OneTimeWorkRequestBuilder<SyncWorker>()
            .setConstraints(
                Constraints.Builder()
                    .setRequiredNetworkType(NetworkType.CONNECTED)
                    .build(),
            )
            .build()

        WorkManager.getInstance(context).enqueueUniqueWork(
            ONETIME_NAME,
            // The user asked again; the newest request is the one that matters.
            ExistingWorkPolicy.REPLACE,
            request,
        )
    }

    /** Cancel everything (sign-out). */
    fun cancelAll(context: Context) {
        WorkManager.getInstance(context).cancelUniqueWork(PERIODIC_NAME)
        WorkManager.getInstance(context).cancelUniqueWork(ONETIME_NAME)
    }

    private fun min(a: Long, b: Long): Long = if (a < b) a else b
}
