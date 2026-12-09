package com.llmstats.android.domain

/**
 * Whether a dismissed badge should be re-posted.
 *
 * Since Android 14 an `setOngoing(true)` notification can always be swiped away on an
 * unlocked device (it stays non-dismissible only while the screen is locked, under
 * "Clear all", and for call/media/DPC categories, none of which we may claim). The
 * supported way to keep a badge permanently visible is a delete intent that reposts
 * it. Without a limit that turns one angry swipe into an endless loop, so this policy
 * backs off after a few rapid dismissals and stays quiet until the next sync.
 *
 * Pure and time-parameterised so the rule is testable without Android.
 */
object PinPolicy {

    /** Consecutive dismissals tolerated before we stop reposting. */
    const val GRACE_DISMISSALS = 3

    /** Dismissals further apart than this are not treated as a burst. */
    const val BURST_WINDOW_SECONDS = 120

    /** What to do after the user swiped the badge away. */
    sealed interface Decision {
        /** Repost now: pin is on and the user has not asked repeatedly for silence. */
        data object Repost : Decision

        /** Do nothing; the badge comes back on the next sync. */
        data object StayHidden : Decision

        /**
         * Stop reposting for the rest of the sync interval. Emitted when the user has
         * swiped [GRACE_DISMISSALS] times in quick succession, which is an unambiguous
         * "leave it alone" signal.
         */
        data object SuppressUntilNextSync : Decision
    }

    /**
     * @param pinned the user's "Pin badge" setting
     * @param priorDismissals dismissals already counted inside the current burst
     * @param secondsSinceLastDismissal gap to the previous swipe, null when unknown
     */
    fun decide(
        pinned: Boolean,
        priorDismissals: Int,
        secondsSinceLastDismissal: Long?,
    ): Decision {
        if (!pinned) return Decision.StayHidden

        val burst = when {
            priorDismissals <= 0 -> true
            secondsSinceLastDismissal == null -> false
            else -> secondsSinceLastDismissal <= BURST_WINDOW_SECONDS
        }
        val consecutive = if (burst) priorDismissals else 0

        return if (consecutive + 1 > GRACE_DISMISSALS) {
            Decision.SuppressUntilNextSync
        } else {
            Decision.Repost
        }
    }

    /** New dismissal count for the current burst. */
    fun nextCount(
        priorDismissals: Int,
        secondsSinceLastDismissal: Long?,
    ): Int {
        val burst = priorDismissals <= 0 ||
            (secondsSinceLastDismissal != null && secondsSinceLastDismissal <= BURST_WINDOW_SECONDS)
        return if (burst) priorDismissals + 1 else 1
    }
}
