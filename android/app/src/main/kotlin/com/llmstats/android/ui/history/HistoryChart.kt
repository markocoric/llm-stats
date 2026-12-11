package com.llmstats.android.ui.history

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.unit.dp
import com.llmstats.android.domain.ChartPoint
import com.llmstats.android.domain.Format
import com.llmstats.android.domain.HistoryChartData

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
) {
    val labelColor = MaterialTheme.colorScheme.onSurfaceVariant
    val gridColor = MaterialTheme.colorScheme.outline.copy(alpha = 0.30f)
    val gradient = Brush.verticalGradient(
        colors = listOf(accent.copy(alpha = 0.32f), accent.copy(alpha = 0.02f)),
    )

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

            Canvas(
                modifier = Modifier
                    .weight(1f)
                    .fillMaxHeight()
                    .padding(vertical = 6.dp),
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
