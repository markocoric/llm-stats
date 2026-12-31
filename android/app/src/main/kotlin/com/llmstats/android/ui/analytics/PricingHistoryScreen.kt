package com.llmstats.android.ui.analytics

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.llmstats.android.R
import com.llmstats.android.data.AnalyticsLoader
import com.llmstats.android.domain.Format
import com.llmstats.android.domain.PricingHistoryPoint
import com.llmstats.android.theme.DashboardColors
import com.llmstats.android.theme.LocalDarkTheme
import kotlinx.coroutines.launch

private val PricingCardShape = RoundedCornerShape(16.dp)
private val OutputPriceColor = Color(0xFFF97316)

private val PricingProviders = listOf(
    "openai" to "OpenAI",
    "anthropic" to "Anthropic",
    "mistral" to "Mistral",
    "deepseek" to "DeepSeek",
    "ollama" to "Ollama",
    "qwen" to "Qwen",
    "kimi" to "Kimi",
    "mimo" to "Xiaomi MiMo",
    "minimax" to "MiniMax",
    "zai" to "Z.ai",
    "opencode_go" to "OpenCode Go",
)

private sealed interface PricingViewState {
    data object Loading : PricingViewState
    data class Ready(val points: List<PricingHistoryPoint>) : PricingViewState
    data object Error : PricingViewState
}

/**
 * Reference price history: select a provider and see how its recorded input and
 * output prices changed over time. Prices come from the server's
 * `pricing.json` snapshots (`GET /api/v1/pricing-history`).
 */
@Composable
fun PricingHistoryScreen(
    loader: AnalyticsLoader,
    modifier: Modifier = Modifier,
) {
    var provider by remember { mutableStateOf(PricingProviders.first().first) }
    var menuExpanded by remember { mutableStateOf(false) }
    var refreshKey by remember { mutableIntStateOf(0) }
    var recording by remember { mutableStateOf(false) }
    var viewState by remember { mutableStateOf<PricingViewState>(PricingViewState.Loading) }
    val requestSeq = remember { intArrayOf(0) }
    val scope = rememberCoroutineScope()

    LaunchedEffect(provider, refreshKey, loader) {
        requestSeq[0] += 1
        val seq = requestSeq[0]
        viewState = PricingViewState.Loading
        val response = loader.loadPricingHistory(provider)
        if (seq == requestSeq[0]) {
            viewState = if (response == null) {
                PricingViewState.Error
            } else {
                PricingViewState.Ready(response)
            }
        }
    }

    Column(modifier = modifier.fillMaxWidth()) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Box(modifier = Modifier.weight(1f)) {
                OutlinedButton(
                    onClick = { menuExpanded = true },
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Text(text = providerLabel(provider))
                }
                DropdownMenu(
                    expanded = menuExpanded,
                    onDismissRequest = { menuExpanded = false },
                ) {
                    for ((key, label) in PricingProviders) {
                        DropdownMenuItem(
                            text = { Text(label) },
                            onClick = {
                                provider = key
                                menuExpanded = false
                            },
                        )
                    }
                }
            }
            OutlinedButton(
                onClick = {
                    if (!recording) {
                        recording = true
                        scope.launch {
                            val recorded = loader.recordPricing()
                            recording = false
                            if (recorded) refreshKey += 1
                        }
                    }
                },
                enabled = !recording,
            ) {
                Text(if (recording) stringResource(R.string.pricing_recording) else stringResource(R.string.pricing_record))
            }
        }
        Spacer(modifier = Modifier.height(12.dp))

        when (val current = viewState) {
            PricingViewState.Loading -> {
                Box(
                    modifier = Modifier.fillMaxWidth().padding(vertical = 32.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    CircularProgressIndicator()
                }
            }

            PricingViewState.Error -> {
                Text(
                    text = stringResource(R.string.pricing_load_error),
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }

            is PricingViewState.Ready -> {
                val points = current.points.filter {
                    it.inputPrice.isFinite() && it.outputPrice.isFinite()
                }
                if (points.isEmpty()) {
                    Text(
                        text = stringResource(R.string.pricing_empty),
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                } else {
                    PricingHistoryCard(points)
                }
            }
        }
    }
}

@Composable
private fun PricingHistoryCard(points: List<PricingHistoryPoint>) {
    val inputColor = MaterialTheme.colorScheme.primary
    val latest = points.last()

    Card(
        modifier = Modifier.fillMaxWidth(),
        shape = PricingCardShape,
        colors = CardDefaults.cardColors(
            containerColor = DashboardColors.cardColor(LocalDarkTheme.current),
        ),
    ) {
        Column(modifier = Modifier.padding(16.dp)) {
            Text(
                text = stringResource(R.string.pricing_title),
                style = MaterialTheme.typography.titleSmall,
            )
            Spacer(modifier = Modifier.height(4.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                PriceLegend(
                    color = inputColor,
                    label = stringResource(R.string.pricing_input),
                    value = "$" + Format.fixed(latest.inputPrice, 2),
                )
                PriceLegend(
                    color = OutputPriceColor,
                    label = stringResource(R.string.pricing_output),
                    value = "$" + Format.fixed(latest.outputPrice, 2),
                )
            }
            Spacer(modifier = Modifier.height(12.dp))
            PriceLineChart(
                points = points,
                inputColor = inputColor,
                outputColor = OutputPriceColor,
                modifier = Modifier.fillMaxWidth().height(200.dp),
            )
            Spacer(modifier = Modifier.height(8.dp))
            Text(
                text = pluralStringResource(R.plurals.pricing_caption, points.size, points.size),
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

@Composable
private fun PriceLegend(
    color: Color,
    label: String,
    value: String,
) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Box(
            modifier = Modifier
                .size(8.dp)
                .clip(RoundedCornerShape(2.dp))
                .background(color),
        )
        Spacer(modifier = Modifier.width(6.dp))
        Text(
            text = "$label: $value",
            style = MaterialTheme.typography.labelSmall,
            fontWeight = FontWeight.SemiBold,
        )
    }
}

@Composable
private fun PriceLineChart(
    points: List<PricingHistoryPoint>,
    inputColor: Color,
    outputColor: Color,
    modifier: Modifier = Modifier,
) {
    val gridColor = MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.18f)

    Canvas(modifier = modifier) {
        val left = 8.dp.toPx()
        val right = 8.dp.toPx()
        val top = 8.dp.toPx()
        val bottom = 8.dp.toPx()
        val chartWidth = (size.width - left - right).coerceAtLeast(1f)
        val chartHeight = (size.height - top - bottom).coerceAtLeast(1f)

        val maxPrice = points.maxOf { maxOf(it.inputPrice, it.outputPrice) }
            .takeIf { it > 0.0 } ?: 1.0

        for (step in 0..3) {
            val y = top + chartHeight * (step / 3f)
            drawLine(
                color = gridColor,
                start = Offset(left, y),
                end = Offset(left + chartWidth, y),
                strokeWidth = 1.dp.toPx(),
            )
        }

        val lastIndex = (points.size - 1).coerceAtLeast(1)

        fun pointAt(index: Int, value: Double): Offset {
            val x = left + chartWidth * (index.toFloat() / lastIndex.toFloat())
            val y = top + chartHeight * (1f - (value / maxPrice).toFloat())
            return Offset(x, y)
        }

        fun drawSeries(color: Color, value: (PricingHistoryPoint) -> Double) {
            if (points.size == 1) {
                val center = pointAt(0, value(points[0]))
                drawCircle(color = color, radius = 4.dp.toPx(), center = center)
                return
            }
            val path = Path()
            points.forEachIndexed { index, point ->
                val offset = pointAt(index, value(point))
                if (index == 0) {
                    path.moveTo(offset.x, offset.y)
                } else {
                    path.lineTo(offset.x, offset.y)
                }
            }
            drawPath(
                path = path,
                color = color,
                style = Stroke(
                    width = 2.dp.toPx(),
                    cap = StrokeCap.Round,
                    join = StrokeJoin.Round,
                ),
            )
        }

        drawSeries(inputColor) { it.inputPrice }
        drawSeries(outputColor) { it.outputPrice }
    }
}

private fun providerLabel(key: String): String =
    PricingProviders.firstOrNull { it.first == key }?.second ?: key
