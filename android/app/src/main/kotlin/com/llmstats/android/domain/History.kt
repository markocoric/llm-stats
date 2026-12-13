package com.llmstats.android.domain

import kotlin.math.abs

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
