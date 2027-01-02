package com.llmstats.android.ui.analytics

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.llmstats.android.R
import com.llmstats.android.data.AnalyticsLoader
import com.llmstats.android.domain.AnalyticsResponse
import com.llmstats.android.domain.ChartPoint
import com.llmstats.android.domain.Format
import com.llmstats.android.domain.HistoryChartData
import com.llmstats.android.domain.ProviderBreakdown
import com.llmstats.android.domain.ProviderCatalog
import com.llmstats.android.domain.QuotaUsage
import com.llmstats.android.theme.DashboardColors
import com.llmstats.android.theme.LocalDarkTheme
import com.llmstats.android.ui.history.HistoryChart

private val CardShape = RoundedCornerShape(16.dp)
private val DotShape = CircleShape
private val QueryRanges = listOf("24h", "7d", "30d", "90d")
private const val DefaultRange = "7d"
private val TagFilters = listOf("All", "Personal", "Work")

/** Analytics views: monetary spend, token breakdown and cost intelligence. */
private enum class AnalyticsTab {
    Spend,
    Tokens,
    Cost,
    Pricing,
    Local,
}

@Composable
private fun analyticsTabTitle(tab: AnalyticsTab): String = when (tab) {
    AnalyticsTab.Spend -> stringResource(R.string.analytics_tab_spend)
    AnalyticsTab.Tokens -> stringResource(R.string.analytics_tab_tokens)
    AnalyticsTab.Cost -> stringResource(R.string.analytics_tab_cost)
    AnalyticsTab.Pricing -> stringResource(R.string.analytics_tab_pricing)
    AnalyticsTab.Local -> stringResource(R.string.analytics_tab_local)
}

@Composable
private fun tagFilterTitle(option: String): String = when (option) {
    "All" -> stringResource(R.string.analytics_tag_all)
    "Personal" -> stringResource(R.string.personal)
    "Work" -> stringResource(R.string.work)
    else -> option
}

/** What the analytics screen renders; kept separate from the network outcome. */
private sealed interface AnalyticsViewState {
    data object Loading : AnalyticsViewState
    data class Ready(val response: AnalyticsResponse) : AnalyticsViewState
    data object Empty : AnalyticsViewState
    data object Error : AnalyticsViewState
}

/**
 * Cross-provider spend analytics served from materialized daily aggregates.
 *
 * The server owns the aggregation (`GET /api/v1/analytics`), so the client no
 * longer derives totals or burn rates from the summary; it only selects a range
 * and renders the daily series and provider breakdown the server returns.
 */
@Composable
fun AnalyticsScreen(
    loader: AnalyticsLoader,
    modifier: Modifier = Modifier,
) {
    var range by remember { mutableStateOf(DefaultRange) }
    var tagFilter by remember { mutableStateOf("All") }
    var tab by remember { mutableStateOf(AnalyticsTab.Spend) }
    var viewState by remember { mutableStateOf<AnalyticsViewState>(AnalyticsViewState.Loading) }
    val requestSeq = remember { intArrayOf(0) }

    LaunchedEffect(range, tagFilter, loader) {
        requestSeq[0] += 1
        val seq = requestSeq[0]
        viewState = AnalyticsViewState.Loading
        val tag = if (tagFilter == "All") "" else tagFilter
        val response = loader.load(range, tag)
        if (seq == requestSeq[0]) {
            viewState = when {
                response == null -> AnalyticsViewState.Error
                response.dailyData.isEmpty() && response.providerBreakdown.isEmpty() &&
                    response.totalSpendUsd <= 0.0 && response.totalTokens <= 0 ->
                    AnalyticsViewState.Empty
                else -> AnalyticsViewState.Ready(response)
            }
        }
    }

    Column(
        modifier = modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 16.dp, vertical = 12.dp),
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            for (option in QueryRanges) {
                FilterChip(
                    selected = option == range,
                    onClick = { range = option },
                    label = { Text(option) },
                )
            }
        }
        Spacer(modifier = Modifier.height(4.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            for (option in TagFilters) {
                FilterChip(
                    selected = option == tagFilter,
                    onClick = { tagFilter = option },
                    label = { Text(tagFilterTitle(option)) },
                )
            }
        }
        Spacer(modifier = Modifier.height(8.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            for (option in AnalyticsTab.entries) {
                FilterChip(
                    selected = option == tab,
                    onClick = { tab = option },
                    label = { Text(analyticsTabTitle(option)) },
                )
            }
        }
        Spacer(modifier = Modifier.height(12.dp))

        if (tab == AnalyticsTab.Cost) {
            CostIntelligenceScreen(loader = loader)
            Spacer(modifier = Modifier.height(20.dp))
            PlanRecommendationScreen(loader = loader)
        } else if (tab == AnalyticsTab.Pricing) {
            PricingHistoryScreen(loader = loader)
        } else if (tab == AnalyticsTab.Local) {
            LocalOllamaTab(loader = loader)
        } else {
            when (val current = viewState) {
                AnalyticsViewState.Loading -> {
                    Box(
                        modifier = Modifier.fillMaxWidth().padding(vertical = 32.dp),
                        contentAlignment = Alignment.Center,
                    ) {
                        CircularProgressIndicator()
                    }
                }

                AnalyticsViewState.Empty -> {
                    Text(
                        text = stringResource(R.string.analytics_no_spend),
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }

                AnalyticsViewState.Error -> {
                    Text(
                        text = stringResource(R.string.analytics_load_error),
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }

                is AnalyticsViewState.Ready -> {
                    val response = current.response
                    when (tab) {
                        AnalyticsTab.Spend -> {
                            TotalSpend(response)
                            val chart = response.toSpendChartData()
                            if (chart != null) {
                                Spacer(modifier = Modifier.height(16.dp))
                                SpendChart(chart)
                            }
                            Spacer(modifier = Modifier.height(16.dp))
                            ProviderUsageList(response.providerBreakdown)
                        }
                        AnalyticsTab.Tokens -> TokensContent(response)
                        AnalyticsTab.Cost, AnalyticsTab.Pricing, AnalyticsTab.Local -> Unit
                    }
                }
            }
        }
    }
}

@Composable
private fun TotalSpend(response: AnalyticsResponse) {
    val total = response.totalSpendUsd.takeIf { it.isFinite() && it > 0.0 }
    Card(
        modifier = Modifier.fillMaxWidth(),
        shape = CardShape,
        colors = CardDefaults.cardColors(
            containerColor = DashboardColors.cardColor(LocalDarkTheme.current),
        ),
    ) {
        Column(modifier = Modifier.padding(16.dp)) {
            Text(
                text = stringResource(R.string.analytics_total_spend_range, response.range.ifBlank { DefaultRange }),
                style = MaterialTheme.typography.labelLarge,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Spacer(modifier = Modifier.height(4.dp))
            if (total == null) {
                Text(
                    text = stringResource(R.string.analytics_no_spend),
                    style = MaterialTheme.typography.titleMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            } else {
                Text(
                    text = "$" + Format.fixed(total, 2),
                    style = MaterialTheme.typography.headlineLarge,
                    fontWeight = FontWeight.Bold,
                )
                Spacer(modifier = Modifier.height(2.dp))
                Text(
                    text = stringResource(
                        R.string.analytics_tokens_count,
                        tokenText(response.totalTokens, response.isEstimated),
                    ),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
    }
}

@Composable
private fun TokensContent(response: AnalyticsResponse) {
    val hasTokens = response.totalTokens > 0 ||
        response.totalInputTokens > 0 ||
        response.totalOutputTokens > 0
    if (!hasTokens) {
        Text(
            text = stringResource(R.string.analytics_no_tokens),
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        return
    }

    TokenSummary(response)
    if (response.dailyData.isNotEmpty()) {
        Spacer(modifier = Modifier.height(16.dp))
        TokenStackedChart(response.dailyData)
    }
}

@Composable
private fun TokenSummary(response: AnalyticsResponse) {
    Card(
        modifier = Modifier.fillMaxWidth(),
        shape = CardShape,
        colors = CardDefaults.cardColors(
            containerColor = DashboardColors.cardColor(LocalDarkTheme.current),
        ),
    ) {
        Column(modifier = Modifier.padding(16.dp)) {
            Text(
                text = stringResource(R.string.analytics_tokens_range, response.range.ifBlank { DefaultRange }),
                style = MaterialTheme.typography.labelLarge,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Spacer(modifier = Modifier.height(4.dp))
            Text(
                text = tokenText(response.totalTokens, response.isEstimated),
                style = MaterialTheme.typography.headlineLarge,
                fontWeight = FontWeight.Bold,
            )
            Spacer(modifier = Modifier.height(8.dp))
            val estimatePrefix = if (response.isEstimated) "≈ " else ""
            Row(horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                Text(
                    text = stringResource(
                        R.string.analytics_input,
                        estimatePrefix + Format.compactTokens(response.totalInputTokens),
                    ),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Text(
                    text = stringResource(
                        R.string.analytics_output,
                        estimatePrefix + Format.compactTokens(response.totalOutputTokens),
                    ),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            if (response.tokensPerDollar.isFinite() && response.tokensPerDollar > 0.0) {
                Spacer(modifier = Modifier.height(4.dp))
                Text(
                    text = stringResource(R.string.analytics_tokens_per_dollar, Format.compactName(response.tokensPerDollar)),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.primary,
                )
            }
        }
    }
}

/** Prefixes a compact token count with an approximation marker when estimated. */
private fun tokenText(tokens: Long, isEstimated: Boolean): String {
    val formatted = Format.compactTokens(tokens)
    return if (isEstimated) "≈ $formatted" else formatted
}

@Composable
private fun TokenStackedChart(days: List<com.llmstats.android.domain.DailyDataPoint>) {
    val usable = days.filter { it.date.isNotBlank() }
    if (usable.isEmpty()) return

    val totals = usable.map { day ->
        val split = day.inputTokens + day.outputTokens
        if (split > 0) {
            day.inputTokens.coerceAtLeast(0) to day.outputTokens.coerceAtLeast(0)
        } else {
            0L to day.tokens.coerceAtLeast(0)
        }
    }
    val maxTotal = totals.maxOf { (input, output) -> (input + output).toFloat() }
        .takeIf { it > 0f } ?: 1f

    Card(
        modifier = Modifier.fillMaxWidth(),
        shape = CardShape,
        colors = CardDefaults.cardColors(
            containerColor = DashboardColors.cardColor(LocalDarkTheme.current),
        ),
    ) {
        Column(modifier = Modifier.padding(16.dp)) {
            Text(
                text = stringResource(R.string.analytics_daily_tokens),
                style = MaterialTheme.typography.titleSmall,
            )
            Spacer(modifier = Modifier.height(8.dp))
            Row(
                modifier = Modifier.fillMaxWidth().height(160.dp),
                verticalAlignment = Alignment.Bottom,
                horizontalArrangement = Arrangement.spacedBy(2.dp),
            ) {
                for ((input, output) in totals) {
                    val total = (input + output).toFloat()
                    val totalHeight = 160.dp * (total / maxTotal)
                    val outputHeight = if (total > 0f) totalHeight * (output.toFloat() / total) else 0.dp
                    val inputHeight = totalHeight - outputHeight
                    Column(
                        modifier = Modifier.weight(1f).fillMaxHeight(),
                        verticalArrangement = Arrangement.Bottom,
                    ) {
                        if (outputHeight > 0.dp) {
                            Box(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .height(outputHeight)
                                    .background(MaterialTheme.colorScheme.primary),
                            )
                        }
                        if (inputHeight > 0.dp) {
                            Box(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .height(inputHeight)
                                    .background(MaterialTheme.colorScheme.tertiary),
                            )
                        }
                    }
                }
            }
            Spacer(modifier = Modifier.height(8.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                Text(
                    text = stringResource(R.string.analytics_legend_input),
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.tertiary,
                )
                Text(
                    text = stringResource(R.string.analytics_legend_output),
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.primary,
                )
            }
        }
    }
}

@Composable
private fun SpendChart(chart: HistoryChartData) {
    Card(
        modifier = Modifier.fillMaxWidth(),
        shape = CardShape,
        colors = CardDefaults.cardColors(
            containerColor = DashboardColors.cardColor(LocalDarkTheme.current),
        ),
    ) {
        Column(modifier = Modifier.padding(16.dp)) {
            Text(
                text = stringResource(R.string.analytics_daily_spend),
                style = MaterialTheme.typography.titleSmall,
            )
            Spacer(modifier = Modifier.height(8.dp))
            HistoryChart(
                data = chart,
                accent = MaterialTheme.colorScheme.primary,
                modifier = Modifier.fillMaxWidth().height(180.dp),
                valueLabel = stringResource(R.string.analytics_value_spent),
            )
        }
    }
}

@Composable
private fun ProviderUsageList(entries: List<ProviderBreakdown>) {
    val providers = entries
        .filter { it.spendUsd.isFinite() && it.spendUsd > 0.0 }
        .sortedWith(
            compareByDescending<ProviderBreakdown> { it.spendUsd }
                .thenBy { it.provider },
        )

    if (providers.isEmpty()) return

    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
        for (entry in providers) {
            ProviderUsageCard(entry)
        }
    }
}

@Composable
private fun ProviderUsageCard(entry: ProviderBreakdown) {
    val accent = DashboardColors.providerColor(entry.provider)
    val fraction = (entry.percentage / 100.0).toFloat().coerceIn(0f, 1f)
    val percent = entry.percentage.takeIf { it.isFinite() }?.toInt() ?: 0

    Card(
        modifier = Modifier.fillMaxWidth(),
        shape = CardShape,
        colors = CardDefaults.cardColors(
            containerColor = DashboardColors.cardColor(LocalDarkTheme.current),
        ),
    ) {
        Row(
            modifier = Modifier.padding(12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            ProviderIcon(
                provider = entry.provider,
                accent = accent,
                size = 18.dp,
                contentDescription = ProviderCatalog.title(entry.provider),
            )
            Spacer(modifier = Modifier.width(10.dp))
            Column(modifier = Modifier.weight(1f)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        text = ProviderCatalog.title(entry.provider),
                        style = MaterialTheme.typography.titleSmall,
                        modifier = Modifier.weight(1f),
                    )
                    Text(
                        text = "$" + Format.fixed(entry.spendUsd, 2),
                        style = MaterialTheme.typography.titleSmall,
                        fontWeight = FontWeight.SemiBold,
                    )
                }
                Spacer(modifier = Modifier.height(2.dp))
                Text(
                    text = stringResource(R.string.analytics_percent_of_spend, percent),
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Spacer(modifier = Modifier.height(6.dp))
                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(6.dp)
                        .clip(RoundedCornerShape(3.dp))
                        .background(DashboardColors.trackColor(LocalDarkTheme.current)),
                ) {
                    Box(
                        modifier = Modifier
                            .fillMaxWidth(fraction)
                            .fillMaxHeight()
                            .clip(RoundedCornerShape(3.dp))
                            .background(
                                Brush.horizontalGradient(
                                    listOf(accent.copy(alpha = 0.78f), accent),
                                ),
                            ),
                    )
                }
                if (entry.quotas.isNotEmpty()) {
                    Spacer(modifier = Modifier.height(8.dp))
                    for (quota in entry.quotas) {
                        QuotaCard(quota)
                    }
                }
            }
        }
    }
}

/** One quota type's usage inside a provider card (e.g. API vs Vibe budget). */
@Composable
private fun QuotaCard(quota: QuotaUsage) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(top = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(modifier = Modifier.weight(1f)) {
            Text(
                text = quota.quotaLabel.ifBlank { quota.quotaType },
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            if (quota.usageTokens > 0) {
                Text(
                    text = stringResource(
                        R.string.analytics_tokens_count,
                        tokenText(quota.usageTokens, quota.isEstimated),
                    ),
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        Text(
            text = "$" + Format.fixed(quota.usageUsd, 2),
            style = MaterialTheme.typography.labelMedium,
            fontWeight = FontWeight.SemiBold,
        )
    }
}

@Composable
private fun ProviderIcon(
    provider: String,
    accent: Color,
    size: Dp,
    contentDescription: String?,
) {
    val iconRes = ProviderCatalog.iconRes(provider)
    if (iconRes != null) {
        Image(
            painter = painterResource(iconRes),
            contentDescription = contentDescription,
            colorFilter = ColorFilter.tint(accent),
            modifier = Modifier.size(size),
        )
    } else {
        Box(
            modifier = Modifier
                .size(9.dp)
                .clip(DotShape)
                .background(accent),
        )
    }
}

/**
 * Turns the server's daily spend series into chart geometry for [HistoryChart].
 * A daily date has no clock component, so it is anchored to midnight UTC for
 * the shared axis label formatter.
 */
private fun AnalyticsResponse.toSpendChartData(): HistoryChartData? {
    val days = dailyData.filter { it.date.isNotBlank() && it.spendUsd.isFinite() }
    if (days.isEmpty()) return null

    val maxSpend = days.maxOf { it.spendUsd }
    val maxY = if (maxSpend > 0.0) maxSpend * 1.1 else 1.0
    val range = (maxY - 0.0).takeIf { it > 0.0 } ?: 1.0
    val lastIndex = (days.size - 1).coerceAtLeast(1)
    val points = days.mapIndexed { index, day ->
        ChartPoint(
            x = index.toFloat() / lastIndex.toFloat(),
            y = ((day.spendUsd / range).toFloat()).coerceIn(0f, 1f),
            remaining = day.spendUsd,
            fetchedAt = "${day.date}T00:00:00Z",
        )
    }

    return HistoryChartData(
        points = points,
        unit = "USD",
        minY = 0.0,
        maxY = maxY,
        okCount = days.size,
        latestValue = days.lastOrNull()?.spendUsd,
        firstAt = days.first().date + "T00:00:00Z",
        lastAt = days.last().date + "T00:00:00Z",
    )
}
