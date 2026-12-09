package com.llmstats.android.notify

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.util.Log
import com.llmstats.android.AppContainer
import com.llmstats.android.container
import com.llmstats.android.domain.PinPolicy
import com.llmstats.android.sync.SyncScheduler

/**
 * Handles notification actions.
 *
 * The dismissal branch is where the Android 14+ reality is dealt with: an ongoing
 * notification can be swiped away, and there is no supported way to prevent it.
 * Default behaviour respects that gesture (the badge returns on the next sync,
 * i.e. within the user's chosen interval). Users who want menu-bar-like
 * permanence opt into "pin badge", which reposts immediately — an explicit choice
 * rather than a silent nag loop.
 */
class BadgeActionReceiver : BroadcastReceiver() {

    override fun onReceive(context: Context, intent: Intent) {
        val container = context.container

        when (intent.action) {
            ACTION_REFRESH -> SyncScheduler.syncNow(context)

            ACTION_DISMISSED -> onDismissed(context, container)

            // The explicit action is the user asking for silence: honour it for the
            // rest of the interval. cancel() does not fire the delete intent, so this
            // does not fight the pin.
            ACTION_HIDE_UNTIL_NEXT_SYNC -> {
                QuotaNotifier.hide(context)
                container.settings.update {
                    it.copy(dismissalCount = PinPolicy.GRACE_DISMISSALS + 1)
                }
            }
        }
    }

    /**
     * Applies [PinPolicy]: repost while the user is merely accidental-swiping, and
     * stop after a burst so an insistent "get out of my shade" is respected until the
     * next sync resets the counter.
     */
    private fun onDismissed(context: Context, container: AppContainer) {
        val settings = container.settings
        val now = System.currentTimeMillis() / 1000
        val prior = settings.current.dismissalCount
        val last = settings.current.lastDismissalAtEpochSecond
        val gap = if (last > 0) now - last else null

        val decision = PinPolicy.decide(
            pinned = settings.current.repinAfterDismissal,
            priorDismissals = prior,
            secondsSinceLastDismissal = gap,
        )
        settings.update {
            it.copy(
                dismissalCount = PinPolicy.nextCount(prior, gap),
                lastDismissalAtEpochSecond = now,
            )
        }

        when (decision) {
            PinPolicy.Decision.Repost ->
                // Repaint from the cached state without waiting for the worker.
                QuotaNotifier.render(context, container.repository.current)

            PinPolicy.Decision.StayHidden -> Unit

            PinPolicy.Decision.SuppressUntilNextSync ->
                Log.i(TAG, "badge dismissed repeatedly; staying quiet until the next sync")
        }
    }

    companion object {
        const val ACTION_REFRESH = "com.llmstats.android.action.REFRESH"
        const val ACTION_DISMISSED = "com.llmstats.android.action.DISMISSED"
        const val ACTION_HIDE_UNTIL_NEXT_SYNC =
            "com.llmstats.android.action.HIDE_UNTIL_NEXT_SYNC"
        private const val TAG = "BadgeAction"
    }
}
