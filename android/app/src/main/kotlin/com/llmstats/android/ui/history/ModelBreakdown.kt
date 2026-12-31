package com.llmstats.android.ui.history

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.llmstats.android.R
import com.llmstats.android.domain.Format
import com.llmstats.android.domain.ModelBreakdownBar
import com.llmstats.android.domain.Snapshot
import com.llmstats.android.domain.toModelBreakdown
import com.llmstats.android.theme.DashboardColors
import com.llmstats.android.theme.LocalDarkTheme

/**
 * Per-model usage chart for the History screen's "Models" tab.
 *
 * Bars are drawn on a plain Compose [Canvas] (no chart dependency) and the
 * labels live as ordinary [Text] rows below, so TalkBack and large font scales
 * still read the breakdown. The provider accent drives the bar colours, with
 * slightly different intensities per model.
 *
 * Providers that do not report a breakdown render an explicit fallback message
 * instead of an empty chart.
 */
@Composable
fun ModelBreakdownSection(
    snapshot: Snapshot?,
    accent: Color,
    modifier: Modifier = Modifier,
) {
    val breakdown = snapshot?.toModelBreakdown().orEmpty()
    if (breakdown.isEmpty()) {
        Box(
            modifier = modifier.fillMaxWidth().height(220.dp),
            contentAlignment = Alignment.Center,
        ) {
            Text(
                text = stringResource(R.string.model_breakdown_unavailable),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        return
    }

    val trackColor = DashboardColors.trackColor(LocalDarkTheme.current)

    Column(modifier = modifier.fillMaxWidth()) {
        Text(
            text = stringResource(R.string.model_breakdown_title),
            style = MaterialTheme.typography.titleSmall,
            color = accent,
        )
        Spacer(modifier = Modifier.height(12.dp))

        Canvas(
            modifier = Modifier
                .fillMaxWidth()
                .height(180.dp)
                .padding(horizontal = 4.dp),
        ) {
            val count = breakdown.size.coerceAtLeast(1)
            val slotWidth = size.width / count
            val barWidth = (slotWidth * 0.55f).coerceAtMost(56.dp.toPx())
            val corner = CornerRadius(4.dp.toPx(), 4.dp.toPx())
            val bottom = size.height

            for (index in 0 until 4) {
                val y = size.height * index / 4f
                drawLine(
                    color = trackColor,
                    start = Offset(0f, y),
                    end = Offset(size.width, y),
                    strokeWidth = 1.dp.toPx(),
                )
            }

            breakdown.forEachIndexed { index, item ->
                val barHeight = (size.height * item.fractionOfMax).coerceAtLeast(4.dp.toPx())
                val left = slotWidth * index + (slotWidth - barWidth) / 2f
                drawRoundRect(
                    color = barColor(accent, index, breakdown.size),
                    topLeft = Offset(left, bottom - barHeight),
                    size = Size(barWidth, barHeight),
                    cornerRadius = corner,
                )
            }
        }

        Spacer(modifier = Modifier.height(12.dp))

        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            breakdown.forEachIndexed { index, item ->
                ModelRow(
                    item = item,
                    color = barColor(accent, index, breakdown.size),
                )
            }
        }
    }
}

@Composable
private fun ModelRow(item: ModelBreakdownBar, color: Color) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(
            modifier = Modifier
                .size(10.dp)
                .clip(RoundedCornerShape(2.dp))
                .background(color),
        )
        Spacer(modifier = Modifier.width(8.dp))
        Column(modifier = Modifier.weight(1f)) {
            Text(
                text = item.modelName,
                style = MaterialTheme.typography.bodySmall,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                text = stringResource(R.string.model_breakdown_share, Format.value(item.sharePercent, "PERCENT")),
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        Text(
            text = Format.value(item.usage, item.unit),
            style = MaterialTheme.typography.bodySmall,
            fontWeight = FontWeight.SemiBold,
            color = color,
        )
    }
}

/** One accent hue, stepped from full saturation down so adjacent bars differ. */
private fun barColor(accent: Color, index: Int, count: Int): Color {
    if (count <= 1) return accent
    val step = index.toFloat() / (count - 1).toFloat()
    return lerp(accent, accent.copy(alpha = 0.45f), step)
}
