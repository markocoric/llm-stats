package com.llmstats.android.ui.history

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import com.llmstats.android.R
import com.llmstats.android.domain.ChartPoint
import com.llmstats.android.domain.Format
import com.llmstats.android.domain.HistoryChartData
import com.llmstats.android.theme.DashboardColors
import kotlin.math.abs

/**
 * The remaining-balance line chart, drawn on a plain Compose [Canvas].
 *
 * No chart dependency: the dependency pins in `gradle/libs.versions.toml` are
 * tied to compileSdk 36 / BOM 2026.06.00 and adding Vico or MPAndroidChart would
 * drag in a newer toolchain (§17). This mirrors the web Chart.js config directly:
 * four horizontal grid lines, a provider-accent line with a vertical fill
 * gradient, and `spanGaps: false` — a failed snapshot breaks the line instead of
 * being interpolated over.
 *
 * Tapping the plot selects the nearest successful reading and shows a tooltip,
 * the touch equivalent of the web chart's `interaction: { mode: 'index' }`
 * tooltip. Tapping the selected slot again clears it. The reading is drawn as a
 * ring on the line inside the Canvas and as a card over the top of the plot,
 * matching the dashboard's dark `rgba(8, 13, 26, .94)` tooltip.
 *
 * Geometry is already normalized in [HistoryChartData] (pure Kotlin); this
 * composable only maps `0..1` fractions to pixels. Axis labels are ordinary
 * [Text] composables outside the Canvas, so they use the app's typography,
 * respect font scale and are readable to TalkBack.
 *
 * [modifier] must give the column a bounded height (the caller uses 220.dp).
 */
@Composable
fun HistoryChart(
    data: HistoryChartData,
    accent: Color,
    modifier: Modifier = Modifier,
    valueLabel: String? = null,
) {
    val labelColor = MaterialTheme.colorScheme.onSurfaceVariant
    val gridColor = MaterialTheme.colorScheme.outline.copy(alpha = 0.30f)
    val gradient = Brush.verticalGradient(
        colors = listOf(accent.copy(alpha = 0.32f), accent.copy(alpha = 0.02f)),
    )

    // The selected slot, reset whenever a new response replaces the chart (a range
    // switch), so a stale tooltip can never outlive its data.
    var selectedIndex by remember(data) { mutableStateOf<Int?>(null) }
    val selected = selectedIndex?.let(data.points::getOrNull)

    // Split into runs of consecutive plotted points; a null `remaining` is a gap.
    val segments = mutableListOf<MutableList<ChartPoint>>()
    var current = mutableListOf<ChartPoint>()
    for (point in data.points) {
        if (point.remaining != null) {
            current.add(point)
        } else if (current.isNotEmpty()) {
            segments.add(current)
            current = mutableListOf()
        }
    }
    if (current.isNotEmpty()) segments.add(current)

    Column(modifier = modifier) {
        Row(modifier = Modifier.weight(1f).fillMaxWidth()) {
            Column(
                modifier = Modifier.width(64.dp).fillMaxHeight(),
                verticalArrangement = Arrangement.SpaceBetween,
            ) {
                Text(
                    text = Format.axisValue(data.maxY, data.unit),
                    style = MaterialTheme.typography.labelSmall,
                    color = labelColor,
                    maxLines = 1,
                )
                Text(
                    text = Format.axisValue(data.minY, data.unit),
                    style = MaterialTheme.typography.labelSmall,
                    color = labelColor,
                    maxLines = 1,
                )
            }

            Box(modifier = Modifier.weight(1f).fillMaxHeight()) {
                Canvas(
                    modifier = Modifier
                        .fillMaxSize()
                        .padding(vertical = 6.dp)
                        .pointerInput(data.points) {
                            detectTapGestures { tap ->
                                // Same inset as the draw pass below: the plot is
                                // shortened by the stroke plus a 2dp breathing gap,
                                // so a tap is mapped in that exact coordinate space.
                                val inset = 2.dp.toPx() + 2.dp.toPx()
                                val usableW = size.width - inset * 2
                                if (usableW <= 0f || data.points.isEmpty()) {
                                    return@detectTapGestures
                                }
                                val fraction = ((tap.x - inset) / usableW)
                                    .coerceIn(0f, 1f)
                                // Nearest by x among points that actually plot; a
                                // gap has nothing to show in a tooltip.
                                val nearest = data.points.withIndex()
                                    .filter { it.value.remaining != null }
                                    .minByOrNull { abs(it.value.x - fraction) }
                                    ?.index
                                selectedIndex =
                                    if (nearest == null || nearest == selectedIndex) {
                                        null
                                    } else {
                                        nearest
                                    }
                            }
                        },
                ) {
                    val strokePx = 2.dp.toPx()
                    val inset = strokePx + 2.dp.toPx()
                    val usableW = size.width - inset * 2
                    val usableH = size.height - inset * 2
                    val bottom = inset + usableH

                    fun px(x: Float) = inset + x * usableW
                    fun py(y: Float) = inset + (1f - y) * usableH

                    for (i in 0..4) {
                        val y = size.height * i / 4f
                        drawLine(gridColor, Offset(0f, y), Offset(size.width, y), 1.dp.toPx())
                    }

                    for (segment in segments) {
                        val line = Path()
                        val area = Path()
                        segment.forEachIndexed { index, point ->
                            val x = px(point.x)
                            val y = py(point.y)
                            if (index == 0) {
                                line.moveTo(x, y)
                                area.moveTo(x, bottom)
                                area.lineTo(x, y)
                            } else {
                                line.lineTo(x, y)
                                area.lineTo(x, y)
                            }
                        }

                        if (segment.size > 1) {
                            area.lineTo(px(segment.last().x), bottom)
                            area.close()
                            drawPath(area, gradient)
                            drawPath(line, accent, style = Stroke(width = strokePx))
                        } else {
                            // A lone reading still deserves a visible marker.
                            val point = segment.first()
                            drawCircle(accent, 3.dp.toPx(), Offset(px(point.x), py(point.y)))
                        }
                    }

                    // The web's `pointHoverRadius` marker, drawn as a ring so it
                    // stays visible where the line and the dot share the accent.
                    selected?.let { point ->
                        val center = Offset(px(point.x), py(point.y))
                        drawCircle(accent, 6.dp.toPx(), center)
                        drawCircle(Color.White, 3.dp.toPx(), center)
                    }
                }

                selected?.let { point ->
                    ChartTooltip(
                        point = point,
                        unit = data.unit,
                        valueLabel = valueLabel ?: stringResource(R.string.history_value_remaining),
                        accent = accent,
                        modifier = Modifier
                            .align(Alignment.TopCenter)
                            .padding(top = 8.dp),
                    )
                }
            }
        }

        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(start = 64.dp, top = 4.dp),
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Text(
                text = Format.axisLabel(data.firstAt),
                style = MaterialTheme.typography.labelSmall,
                color = labelColor,
            )
            Text(
                text = Format.axisLabel(data.lastAt),
                style = MaterialTheme.typography.labelSmall,
                color = labelColor,
            )
        }
    }
}

/**
 * Tap readout for one slot: the value first, then the slot's date, on the same
 * dark `rgba(8, 13, 26, .94)` surface as the web chart's tooltip, with a provider
 * accent border tying it to the line it describes.
 */
@Composable
private fun ChartTooltip(
    point: ChartPoint,
    unit: String,
    valueLabel: String,
    accent: Color,
    modifier: Modifier = Modifier,
) {
    Card(
        modifier = modifier,
        shape = RoundedCornerShape(8.dp),
        colors = CardDefaults.cardColors(containerColor = DashboardColors.tooltipColor()),
        border = BorderStroke(1.dp, accent.copy(alpha = 0.55f)),
    ) {
        Column(modifier = Modifier.padding(horizontal = 10.dp, vertical = 8.dp)) {
            Text(
                text = "${Format.value(point.remaining, unit)} $valueLabel",
                style = MaterialTheme.typography.bodySmall,
                color = accent,
            )
            val label = Format.axisLabel(point.fetchedAt)
            if (label.isNotBlank()) {
                Text(
                    text = label,
                    style = MaterialTheme.typography.labelSmall,
                    color = DashboardColors.tooltipTextColor(),
                )
            }
        }
    }
}
