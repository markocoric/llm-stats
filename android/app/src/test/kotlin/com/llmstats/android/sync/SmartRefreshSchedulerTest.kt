package com.llmstats.android.sync

import com.llmstats.android.data.SmartRefreshMode
import com.llmstats.android.domain.Snapshot
import org.junit.Assert.assertEquals
import org.junit.Test

/** Thresholds and stability maths behind Smart Refresh. */
class SmartRefreshSchedulerTest {

    private val minute = 60_000L

    private fun snapshots(vararg remaining: Double?) =
        remaining.map { Snapshot(status = "ok", remaining = it) }

    @Test
    fun disabledAlwaysUsesTheBaseInterval() {
        assertEquals(
            45 * minute,
            SmartRefreshScheduler.nextIntervalMillis(
                mode = SmartRefreshMode.DISABLED,
                baseIntervalMillis = 45 * minute,
                batteryLevel = 5,
                quotaStability = 0.0,
            ),
        )
    }

    @Test
    fun batteryFriendlySlowsDownOnlyBelowTwentyPercent() {
        assertEquals(
            60 * minute,
            SmartRefreshScheduler.nextIntervalMillis(
                mode = SmartRefreshMode.BATTERY_FRIENDLY,
                baseIntervalMillis = 15 * minute,
                batteryLevel = 19,
                quotaStability = 0.5,
            ),
        )
        assertEquals(
            15 * minute,
            SmartRefreshScheduler.nextIntervalMillis(
                mode = SmartRefreshMode.BATTERY_FRIENDLY,
                baseIntervalMillis = 15 * minute,
                batteryLevel = 20,
                quotaStability = 0.5,
            ),
        )
    }

    @Test
    fun adaptiveCriticalBatteryWinsOverQuotaStability() {
        assertEquals(
            60 * minute,
            SmartRefreshScheduler.nextIntervalMillis(
                mode = SmartRefreshMode.ADAPTIVE,
                baseIntervalMillis = 15 * minute,
                batteryLevel = 14,
                quotaStability = 0.0,
            ),
        )
    }

    @Test
    fun adaptiveUsesAggressiveIntervalWhenQuotaCollapses() {
        assertEquals(
            5 * minute,
            SmartRefreshScheduler.nextIntervalMillis(
                mode = SmartRefreshMode.ADAPTIVE,
                baseIntervalMillis = 30 * minute,
                batteryLevel = 80,
                quotaStability = 0.05,
            ),
        )
    }

    @Test
    fun adaptiveKeepsBaseForModerateChangeAndSlowsDownWhenStable() {
        assertEquals(
            30 * minute,
            SmartRefreshScheduler.nextIntervalMillis(
                mode = SmartRefreshMode.ADAPTIVE,
                baseIntervalMillis = 30 * minute,
                batteryLevel = 80,
                quotaStability = 0.3,
            ),
        )
        assertEquals(
            30 * minute,
            SmartRefreshScheduler.nextIntervalMillis(
                mode = SmartRefreshMode.ADAPTIVE,
                baseIntervalMillis = 15 * minute,
                batteryLevel = 80,
                quotaStability = 0.9,
            ),
        )
    }

    @Test
    fun stabilityIsHighForUnchangedQuotaAndLowForLargeChanges() {
        assertEquals(1.0, SmartRefreshScheduler.quotaStability(snapshots(80.0, 80.0, 80.0)), 0.0001)
        assertEquals(
            0.5,
            SmartRefreshScheduler.quotaStability(snapshots(80.0)),
            0.0001,
        )
        val collapsing = SmartRefreshScheduler.quotaStability(
            snapshots(100.0, 50.0, 10.0, 90.0, 20.0),
        )
        assertEquals(0.0, collapsing, 0.0001)
    }
}
