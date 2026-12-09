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
 *  - unreachable → [Result.retry], so WorkManager's exponential backoff applies;
 *  - 401/403 or an unusable payload → [Result.success]. Retrying a wrong token or
 *    a changed API every 15 minutes would hammer the server and can never fix
 *    itself; the user is told through the badge instead.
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
        }

        publish(state)

        return if (state is RenderState.Unreachable) Result.retry() else Result.success()
    }

    /** Pushes the newest state into the notification, the tile and the widget. */
    private fun publish(state: RenderState) {
        QuotaNotifier.render(applicationContext, state)
        QuotaTile.refresh(applicationContext)
        QuotaWidget.refresh(applicationContext)
    }
}
