package com.llmstats.android.notify

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import com.llmstats.android.container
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

            ACTION_DISMISSED -> {
                container.settings.update {
                    it.copy(lastDismissedAtEpochSecond = System.currentTimeMillis() / 1000)
                }
                if (container.settings.current.repinAfterDismissal) {
                    // Repost from the cached state without waiting for the worker.
                    QuotaNotifier.render(context, container.repository.current)
                }
            }

            ACTION_HIDE_UNTIL_NEXT_SYNC -> {
                QuotaNotifier.hide(context)
                container.settings.update {
                    it.copy(lastDismissedAtEpochSecond = System.currentTimeMillis() / 1000)
                }
            }
        }
    }

    companion object {
        const val ACTION_REFRESH = "com.llmstats.android.action.REFRESH"
        const val ACTION_DISMISSED = "com.llmstats.android.action.DISMISSED"
        const val ACTION_HIDE_UNTIL_NEXT_SYNC =
            "com.llmstats.android.action.HIDE_UNTIL_NEXT_SYNC"
    }
}
