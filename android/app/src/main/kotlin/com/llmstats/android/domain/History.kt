package com.llmstats.android.domain

import kotlin.math.abs
import kotlinx.serialization.SerializationException
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull

/**
 * The only three ranges the server's `range_to_days` accepts
 * (`server/src/routes/api.rs`). Sending a fixed enum means the client can never
 * produce a 400 for an unsupported range, and the labels match
 * `RANGE_LABELS` in the web dashboard.
 */
enum class HistoryRange(val query: String, val label: String) {
    HOURS_24("24h", "last 24 hours"),
    DAYS_7("7d", "last 7 days"),
    DAYS_30("30d", "last 30 days"),
    ;

    companion object {
        /** Web `openHistoryDialog` resets to `7d` on every account. */
        val DEFAULT: HistoryRange = DAYS_7
    }
}

/**
 * One plotted slot. [x] and [y] are normalized to `0..1` so the composable only
 * deals in pixels; [remaining] is `null` for a gap (a failed snapshot or a
 * missing reading), which breaks the line exactly like `spanGaps: false` on the
 * web chart. [y] is measured from the bottom (`0` = [HistoryChartData.minY]).
 *
 * [fetchedAt] is the point's RFC 3339 timestamp, kept so a tap on the chart can
 * label the tooltip with the same date the x-axis shows (`formatShortTime` on
 * the web). A gap carries its timestamp too, even though it plots nothing.
 */
data class ChartPoint(
    val x: Float,
    val y: Float,
    val remaining: Double?,
    val fetchedAt: String,
)

/**
 * Pure, pixel-free description of a history chart.
 *
 * Built on the JVM with no Android types so the geometry (axis bounds, gaps,
 * normalization) is unit-testable. The Canvas turns these fractions into pixels.
 */
data class HistoryChartData(
    val points: List<ChartPoint>,
    val unit: String,
    val minY: Double,
    val maxY: Double,
    val okCount: Int,
    val latestValue: Double?,
    val firstAt: String,
    val lastAt: String,
)

/**
 * Pure description of the usage (spend) chart, the counterpart to
 * [HistoryChartData] built from each snapshot's `used` value.
 *
 * [points] carries the same normalized geometry as [HistoryChartData.points],
 * with the `used` reading in [ChartPoint.remaining] so the same canvas can draw
 * it. [totalUsed] is the increase over the range, [avgDailyUsage] is the burn
 * rate per day, and [daysUntilExhaustion] projects when the current quota runs
 * out (or `null` when there is no limit or no usage to extrapolate from).
 */
data class UsageChartData(
    val points: List<ChartPoint>,
    val unit: String,
    val minY: Double,
    val maxY: Double,
    val okCount: Int,
    val latestValue: Double?,
    val firstAt: String,
    val lastAt: String,
    val totalUsed: Double,
    val avgDailyUsage: Double,
    val daysUntilExhaustion: Double?,
)

/** View adapter so the usage chart reuses [HistoryChart]'s canvas. */
fun UsageChartData.toHistoryChartData(): HistoryChartData = HistoryChartData(
    points = points,
    unit = unit,
    minY = minY,
    maxY = maxY,
    okCount = okCount,
    latestValue = latestValue,
    firstAt = firstAt,
    lastAt = lastAt,
)

/**
 * Turns a history response into usage-chart statistics, or `null` when no
 * snapshot carries a finite `used` reading.
 *
 * `used` is cumulative within the provider's reset period, so the total over
 * the range is the delta between the last and first readings (clamped at zero
 * for a period reset inside the window). The burn rate divides that delta by
 * the observed span in days. Days until exhaustion projects the remaining
 * quota against the burn rate when `limit_total` is known and usage is positive.
 */
fun HistoryResponse.toUsageChartData(): UsageChartData? {
    val ordered = points.sortedBy { it.fetchedAt }
    val ok = ordered.filter { point ->
        point.isOK && point.used?.isFinite() == true
    }
    if (ok.isEmpty()) return null

    val analytics = usageAnalytics
    val unit = analytics?.unit?.takeIf { it.isNotBlank() }
        ?: ok.last().unit.ifBlank { "USD" }
    val values = ok.mapNotNull { it.used }
    val dataMin = values.min()
    val dataMax = values.max()

    val (minY, maxY) = if (unit.equals("PERCENT", ignoreCase = true)) {
        0.0 to 100.0
    } else {
        val span = dataMax - dataMin
        val grace = if (span > 0.0) span * 0.06 else abs(dataMax) * 0.06 + 1.0
        (dataMin - grace) to (dataMax + grace)
    }
    val range = (maxY - minY).takeIf { it > 0.0 } ?: 1.0
    val lastIndex = (ordered.size - 1).coerceAtLeast(1)

    val plotted = ordered.mapIndexed { index, point ->
        val value = if (point.isOK) point.used?.takeIf { it.isFinite() } else null
        ChartPoint(
            x = index.toFloat() / lastIndex.toFloat(),
            y = if (value != null) {
                ((value - minY) / range).toFloat().coerceIn(0f, 1f)
            } else {
                0f
            },
            remaining = value,
            fetchedAt = point.fetchedAt,
        )
    }

    val firstAt = ok.first().fetchedAt
    val lastAt = ok.last().fetchedAt
    val localTotalUsed = (values.last() - values.first()).coerceAtLeast(0.0)
    val totalUsed = analytics?.totalUsed ?: localTotalUsed
    val spanDays = Format.dateFrom(firstAt)?.let { start ->
        Format.dateFrom(lastAt)?.let { end ->
            (end.epochSecond - start.epochSecond) / 86_400.0
        }
    } ?: 0.0
    val localAvgDailyUsage = if (spanDays > 0.0) totalUsed / spanDays else 0.0
    val avgDailyUsage = analytics?.avgDailyUsage ?: localAvgDailyUsage

    val lastPoint = ok.last()
    val limit = lastPoint.limitTotal?.takeIf { it.isFinite() }
    val currentRemaining = lastPoint.remaining?.takeIf { it.isFinite() }
    val localDaysUntilExhaustion =
        if (limit != null && currentRemaining != null && avgDailyUsage > 0.0) {
            ((limit - currentRemaining) / avgDailyUsage).coerceAtLeast(0.0)
        } else {
            null
        }
    val daysUntilExhaustion = if (analytics != null) {
        analytics.daysUntilExhaustion
    } else {
        localDaysUntilExhaustion
    }

    return UsageChartData(
        points = plotted,
        unit = unit,
        minY = minY,
        maxY = maxY,
        okCount = ok.size,
        latestValue = values.lastOrNull(),
        firstAt = ordered.first().fetchedAt,
        lastAt = ordered.last().fetchedAt,
        totalUsed = totalUsed,
        avgDailyUsage = avgDailyUsage,
        daysUntilExhaustion = daysUntilExhaustion,
    )
}

/**
 * Turns the server response into drawable geometry, or `null` when there is
 * nothing to plot (the empty state).
 *
 * Parity with `renderHistory` in `server/web/assets/app.js`:
 *  - only `status == "ok"` and a finite `remaining` are plotted;
 *  - `PERCENT` uses a fixed `0..100` axis, everything else a 6% grace around the
 *    data (Chart.js `grace: '6%'`);
 *  - x is positional by index (a Chart.js category axis), so a failed snapshot
 *    still occupies a slot and breaks the line.
 *
 * The server already returns points oldest-first, but an explicit stable sort on
 * the RFC 3339 string (UTC `Z`, so lexicographic == chronological) protects the
 * chart against a reordered payload from an older or proxied server.
 */
fun HistoryResponse.toChartData(): HistoryChartData? {
    val ordered = points.sortedBy { it.fetchedAt }
    val ok = ordered.filter { point ->
        point.isOK && point.remaining?.isFinite() == true
    }
    if (ok.isEmpty()) return null

    val unit = ok.last().unit.ifBlank { "USD" }
    val values = ok.mapNotNull { it.remaining }
    val dataMin = values.min()
    val dataMax = values.max()

    val (minY, maxY) = if (unit.equals("PERCENT", ignoreCase = true)) {
        0.0 to 100.0
    } else {
        val span = dataMax - dataMin
        val grace = if (span > 0.0) span * 0.06 else abs(dataMax) * 0.06 + 1.0
        (dataMin - grace) to (dataMax + grace)
    }
    val range = (maxY - minY).takeIf { it > 0.0 } ?: 1.0
    val lastIndex = (ordered.size - 1).coerceAtLeast(1)

    val plotted = ordered.mapIndexed { index, point ->
        val value = if (point.isOK) point.remaining?.takeIf { it.isFinite() } else null
        ChartPoint(
            x = index.toFloat() / lastIndex.toFloat(),
            y = if (value != null) {
                ((value - minY) / range).toFloat().coerceIn(0f, 1f)
            } else {
                0f
            },
            remaining = value,
            fetchedAt = point.fetchedAt,
        )
    }

    return HistoryChartData(
        points = plotted,
        unit = unit,
        minY = minY,
        maxY = maxY,
        okCount = ok.size,
        latestValue = values.lastOrNull(),
        firstAt = ordered.first().fetchedAt,
        lastAt = ordered.last().fetchedAt,
    )
}

/**
 * Secondary chart for Mistral's Vibe Code budget.
 *
 * Mistral exposes two independent monthly budgets (`api_budget` and
 * `vibe_budget`); the primary chart follows `api_budget` while this one plots
 * `vibe_budget` when the payload has it. The budget is read from `raw_json`
 * when present, with a fallback to the server's `Vibe Code monthly` window so
 * history points that omit `raw_json` still render the second chart.
 *
 * Returns `null` when no snapshot in the range carries a usable Vibe budget,
 * which is the case for every other provider. Snapshots without the reading
 * keep their x-slot as a gap so the two charts stay time-aligned.
 */
fun HistoryResponse.toVibeChartData(): HistoryChartData? {
    val ordered = points.sortedBy { it.fetchedAt }
    val withVibe = ordered.map { point ->
        point.copy(
            unit = VIBE_UNIT,
            remaining = point.vibeRemaining(),
        )
    }
    return HistoryResponse(
        accountId = accountId,
        range = range,
        points = withVibe,
    ).toChartData()
}

private const val VIBE_UNIT = "USD"

private fun Snapshot.vibeRemaining(): Double? {
    val raw = rawJson.asObject()
        ?.get("vibe_budget")
        ?.let(::vibeBudgetRemaining)
    if (raw != null) return raw

    return windows
        .firstOrNull { it.label.contains("vibe", ignoreCase = true) }
        ?.remaining
        ?.takeIf { it.isFinite() }
}

private fun vibeBudgetRemaining(budget: JsonElement): Double? {
    val objectValue = budget as? JsonObject ?: return null
    val windows = objectValue["windows"] as? JsonArray

    val initial = objectValue.doubleOrNull("initial_budget")
        ?: (windows?.firstOrNull() as? JsonObject)?.doubleOrNull("amount")
    val usedFromWindows = windows
        ?.asSequence()
        ?.mapNotNull { (it as? JsonObject)?.doubleOrNull("used") }
        ?.firstOrNull()
    val used = usedFromWindows ?: if (initial != null) {
        objectValue.doubleOrNull("usage_percentage")?.let { percentage -> initial * percentage / 100.0 }
    } else {
        null
    }

    if (initial == null || used == null) return null
    return (initial - used).takeIf { it.isFinite() }
}

private fun JsonObject.doubleOrNull(key: String): Double? =
    (this[key] as? JsonPrimitive)?.contentOrNull?.toDoubleOrNull()

private fun JsonElement?.asObject(): JsonObject? = when (this) {
    is JsonObject -> this
    is JsonPrimitive -> if (isString) {
        try {
            Json.parseToJsonElement(content) as? JsonObject
        } catch (_: SerializationException) {
            null
        } catch (_: IllegalArgumentException) {
            null
        }
    } else {
        null
    }

    else -> null
}
