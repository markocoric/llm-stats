package com.llmstats.android.sync

import android.content.Context
import android.os.BatteryManager
import com.llmstats.android.data.SettingsStore
import com.llmstats.android.data.SmartRefreshMode
import com.llmstats.android.data.SummaryRepository
import com.llmstats.android.domain.Snapshot
import kotlin.math.abs

/**
 * Chooses the next periodic sync interval.
 *
 * Android's WorkManager is still the only scheduler: this object only decides
 * how long to wait before the next run, based on the user's Smart Refresh mode,
 * the battery level, and whether the quota has been stable across recent syncs.
 *
 * The aggressive interval is deliberately below WorkManager's 15-minute floor;
 * [SyncScheduler] clamps the final value to the platform minimum.
 */
object SmartRefreshScheduler {

    /** The kind of cadence the current state calls for. */
    enum class RefreshMode {
        /** Standard interval chosen by the user. */
        NORMAL,

        /** Faster refresh while the quota is being consumed quickly. */
        AGGRESSIVE,

        /** Slower refresh on low battery or a stable quota. */
        CONSERVATIVE,
    }

    private const val MINUTE_MILLIS = 60_000L

    internal const val AGGRESSIVE_INTERVAL_MILLIS = 5 * MINUTE_MILLIS
    internal const val CONSERVATIVE_INTERVAL_MILLIS = 30 * MINUTE_MILLIS
    internal const val LOW_BATTERY_INTERVAL_MILLIS = 60 * MINUTE_MILLIS

    private const val BATTERY_FRIENDLY_THRESHOLD = 20
    private const val CRITICAL_BATTERY_THRESHOLD = 15
    private const val UNKNOWN_BATTERY_LEVEL = 100
    private const val RECENT_SNAPSHOT_COUNT = 5

    /**
     * Returns the optimal refresh interval in milliseconds.
     *
     * @param context reserved for callers that need Android services; the
     *   battery state is read from [batteryManager] so this stays injectable.
     */
    fun calculateNextInterval(
        context: Context,
        settings: SettingsStore,
        repository: SummaryRepository,
        batteryManager: BatteryManager,
    ): Long {
        val mode = settings.current.smartRefreshMode
        val baseInterval = settings.current.intervalMinutes * MINUTE_MILLIS
        if (mode == SmartRefreshMode.DISABLED) return baseInterval

        val stability = if (mode == SmartRefreshMode.ADAPTIVE) {
            calculateQuotaStability(repository)
        } else {
            NO_DATA_STABILITY
        }
        return nextIntervalMillis(
            mode = mode,
            baseIntervalMillis = baseInterval,
            batteryLevel = batteryLevel(batteryManager),
            quotaStability = stability,
        )
    }

    /**
     * Pure interval decision, separated so the thresholds are unit-testable
     * without an Android [BatteryManager].
     */
    internal fun nextIntervalMillis(
        mode: SmartRefreshMode,
        baseIntervalMillis: Long,
        batteryLevel: Int,
        quotaStability: Double,
    ): Long = when (mode) {
        SmartRefreshMode.DISABLED -> baseIntervalMillis
        SmartRefreshMode.BATTERY_FRIENDLY -> if (batteryLevel < BATTERY_FRIENDLY_THRESHOLD) {
            maxOf(baseIntervalMillis, LOW_BATTERY_INTERVAL_MILLIS)
        } else {
            baseIntervalMillis
        }
        SmartRefreshMode.ADAPTIVE -> when {
            batteryLevel < CRITICAL_BATTERY_THRESHOLD -> LOW_BATTERY_INTERVAL_MILLIS
            quotaStability < 0.1 -> AGGRESSIVE_INTERVAL_MILLIS
            quotaStability < 0.5 -> baseIntervalMillis
            else -> maxOf(baseIntervalMillis, CONSERVATIVE_INTERVAL_MILLIS)
        }
    }

    /**
     * Computes how stable the quota is over the last five snapshots.
     *
     * Returns a value in `0..1`: `0` means the quota is changing rapidly (or
     * collapsing), `1` means successive readings are identical. With fewer than
     * two readings there is no evidence either way, so the neutral `0.5` keeps
     * the user's base interval.
     */
    internal fun calculateQuotaStability(repository: SummaryRepository): Double =
        quotaStability(repository.getRecentSnapshots(RECENT_SNAPSHOT_COUNT))

    internal fun quotaStability(snapshots: List<Snapshot>): Double {
        val readings = snapshots.mapNotNull { snapshot ->
            snapshot.remaining?.takeIf { value -> value.isFinite() }
        }
        if (readings.size < 2) return NO_DATA_STABILITY

        val changes = readings.zipWithNext { a, b -> abs(a - b) }
        val averageChange = changes.average()
        if (averageChange == 0.0) return 1.0

        val meanLevel = readings.map { value -> abs(value) }.average()
        if (meanLevel <= 0.0 || !meanLevel.isFinite()) return 0.0

        // Relative average movement per sync: small movements leave the
        // stability near 1, large drops push it toward 0.
        return (1.0 - averageChange / meanLevel).coerceIn(0.0, 1.0)
    }

    private fun batteryLevel(batteryManager: BatteryManager): Int {
        val level = runCatching {
            batteryManager.getIntProperty(BatteryManager.BATTERY_PROPERTY_CAPACITY)
        }.getOrDefault(UNKNOWN_BATTERY_LEVEL)
        // Batteries report -1 or Int.MIN_VALUE when unsupported; treat unknown
        // as healthy so a missing sensor never forces slow refreshes.
        return if (level in 0..100) level else UNKNOWN_BATTERY_LEVEL
    }

    private const val NO_DATA_STABILITY = 0.5
}
