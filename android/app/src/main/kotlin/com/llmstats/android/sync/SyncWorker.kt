package com.llmstats.android.sync

import android.content.Context
import androidx.work.CoroutineWorker
import androidx.work.WorkerParameters
import com.llmstats.android.container
import com.llmstats.android.data.RenderState
import com.llmstats.android.notify.QuotaNotifier
import com.llmstats.android.tile.QuotaTile
import com.llmstats.android.widget.QuotaWidget

/**
 * One fetch, then repaint every surface from the published state.
 *
 * `Result` mapping is deliberate:
 *  - unreachable or an unusable payload → [Result.retry], so WorkManager's
 *    exponential backoff applies (see [SyncScheduler], which starts at 30 s and
 *    resets to the normal interval on the next success);
 *  - 401/403 → [Result.success]. Retrying a wrong token every 15 minutes would
 *    hammer the server and can never fix itself; the user is told through the
 *    badge and must enter a new token.
 *
 * `Result.retry()` rather than a hand-rolled delay: WorkManager already owns the
 * schedule, persists the backoff across process death and caps it, so a second
 * counter in [com.llmstats.android.data.SettingsStore] would only duplicate it.
 */
class SyncWorker(
    context: Context,
    parameters: WorkerParameters,
) : CoroutineWorker(context, parameters) {

    override suspend fun doWork(): Result {
        val container = applicationContext.container
        val configured = container.settings.current.serverUrl.isNotBlank()

        val state = if (configured) {
            container.repository.sync(reason = "worker")
        } else {
            RenderState.NotConfigured
        }

        // A fresh reading means the badge has a right to be seen again, so clear the
        // dismissal burst that suppressed it. Without this, one annoyed swipe in the
        // morning would keep the badge pinned-off for the rest of the day.
        if (state is RenderState.Fresh) {
            container.settings.update {
                if (it.dismissalCount == 0) it else it.copy(dismissalCount = 0)
            }
            if (container.settings.current.alertsEnabled) {
                QuotaNotifier.checkAlerts(
                    context = applicationContext,
                    summary = state.summary,
                )
            }
        }

        publish(state)

        // Re-evaluate the adaptive interval after the reading was recorded. When
        // the effective interval is unchanged this is a no-op (KEEP), so the
        // current schedule is not reset on every run.
        SyncScheduler.ensurePeriodic(applicationContext)

        return when (state) {
            is RenderState.Unreachable, is RenderState.Invalid -> Result.retry()
            else -> Result.success()
        }
    }

    /** Pushes the newest state into the notification, the tile and the widgets. */
    private suspend fun publish(state: RenderState) {
        QuotaNotifier.render(applicationContext, state)
        QuotaTile.refresh(applicationContext)
        QuotaWidget.refreshNow(applicationContext)
    }
}
