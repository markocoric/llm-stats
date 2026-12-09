package com.llmstats.android.domain

import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * The "badge is always there" promise, and the limit on it.
 *
 * These cases are the contract: pinned means a swipe is answered, but a burst of
 * swipes is treated as a real request for silence rather than an obstacle to beat.
 */
class PinPolicyTest {

    @Test
    fun unpinnedLeavesTheBadgeHiddenUntilNextSync() {
        assertEquals(
            PinPolicy.Decision.StayHidden,
            PinPolicy.decide(pinned = false, priorDismissals = 0, secondsSinceLastDismissal = null),
        )
    }

    @Test
    fun firstAndAccidentalDismissalsAreAnswered() {
        assertEquals(
            PinPolicy.Decision.Repost,
            PinPolicy.decide(pinned = true, priorDismissals = 0, secondsSinceLastDismissal = null),
        )
        assertEquals(
            "a swipe long ago must not count against this one",
            PinPolicy.Decision.Repost,
            PinPolicy.decide(
                pinned = true,
                priorDismissals = 2,
                secondsSinceLastDismissal = (PinPolicy.BURST_WINDOW_SECONDS + 60).toLong(),
            ),
        )
    }

    @Test
    fun aBurstBeyondTheGraceLimitStopsReposting() {
        assertEquals(
            PinPolicy.Decision.SuppressUntilNextSync,
            PinPolicy.decide(
                pinned = true,
                priorDismissals = PinPolicy.GRACE_DISMISSALS,
                secondsSinceLastDismissal = 5L,
            ),
        )
    }

    @Test
    fun graceAllowsExactlyThreeSwipes() {
        val decisions = (0 until PinPolicy.GRACE_DISMISSALS + 1).map {
            PinPolicy.decide(pinned = true, priorDismissals = it, secondsSinceLastDismissal = 3L)
        }
        assertEquals(
            listOf(
                PinPolicy.Decision.Repost,
                PinPolicy.Decision.Repost,
                PinPolicy.Decision.Repost,
                PinPolicy.Decision.SuppressUntilNextSync,
            ),
            decisions,
        )
    }

    @Test
    fun countersRestartAfterTheBurstWindowElapsed() {
        assertEquals(
            "a stale burst restarts the count at 1",
            1,
            PinPolicy.nextCount(priorDismissals = 5, secondsSinceLastDismissal = 3600L),
        )
        assertEquals(2, PinPolicy.nextCount(priorDismissals = 1, secondsSinceLastDismissal = 10L))
        assertEquals(1, PinPolicy.nextCount(priorDismissals = 0, secondsSinceLastDismissal = null))
    }

    @Test
    fun unknownElapsedTimeIsTreatedAsNotABurst() {
        // Conservative choice: without a previous timestamp we must not escalate.
        assertEquals(1, PinPolicy.nextCount(priorDismissals = 4, secondsSinceLastDismissal = null))
    }
}
