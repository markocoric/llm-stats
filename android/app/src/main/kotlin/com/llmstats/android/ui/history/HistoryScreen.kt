package com.llmstats.android.ui.history

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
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
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.llmstats.android.R
import com.llmstats.android.data.ApiClient
import com.llmstats.android.data.HistoryLoader
import com.llmstats.android.domain.AccountSummary
import com.llmstats.android.domain.Format
import com.llmstats.android.domain.HistoryChartData
import com.llmstats.android.domain.HistoryRange
import com.llmstats.android.domain.ProviderCatalog
import com.llmstats.android.domain.UsageChartData
import com.llmstats.android.domain.toChartData
import com.llmstats.android.domain.toHistoryChartData
import com.llmstats.android.domain.toUsageChartData
import com.llmstats.android.domain.toVibeChartData
import com.llmstats.android.theme.DashboardColors

/** What the history screen renders; kept separate from the network outcome. */
private sealed interface HistoryViewState {
    data object Loading : HistoryViewState
    data class Ready(
        val chart: HistoryChartData,
        val vibeChart: HistoryChartData? = null,
        val usageChart: UsageChartData? = null,
    ) : HistoryViewState
    data object Empty : HistoryViewState
    data class Error(val message: String) : HistoryViewState
}

/**
 * Per-account balance history, parity with the web dashboard's History dialog.
 *
 * Range defaults to `7d` on every account (web `openHistoryDialog`), the three
 * chips map one-to-one to the server's accepted ranges, and the provider accent
 * comes from the same palette as the status cards.
 *
 * A plain `historySeq` counter mirrors `loadHistory` in `app.js`: OkHttp calls are
 * blocking and are not interrupted by coroutine cancellation, so when the user
 * taps `30d` while a slow `24h` request is still in flight, only the newest
 * sequence is allowed to publish its result.
 */
@Composable
fun HistoryScreen(
    account: AccountSummary,
    loader: HistoryLoader,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    var range by remember(account.id) { mutableStateOf(HistoryRange.DEFAULT) }
    var showUsage by remember(account.id) { mutableStateOf(false) }
    var showModels by remember(account.id) { mutableStateOf(false) }
    var viewState by remember(account.id) {
        mutableStateOf<HistoryViewState>(HistoryViewState.Loading)
    }
    val requestSeq = remember(account.id) { intArrayOf(0) }

    LaunchedEffect(account.id, range, loader) {
        requestSeq[0] += 1
        val seq = requestSeq[0]
        viewState = HistoryViewState.Loading
        val outcome = loader.load(account.id, range)
        if (seq == requestSeq[0]) {
            viewState = outcome.toViewState(context)
        }
    }

    val accent = DashboardColors.providerColor(account.provider)
    val unit = (viewState as? HistoryViewState.Ready)?.chart?.unit
        ?: account.latest?.unit?.takeIf { it.isNotBlank() }
        ?: "USD"

    Column(
        modifier = modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 16.dp, vertical = 12.dp),
    ) {
        Text(
            text = "${ProviderCatalog.title(account.provider)} · $unit",
            style = MaterialTheme.typography.labelLarge,
            color = accent,
        )
        Spacer(modifier = Modifier.height(10.dp))

        if (!showModels) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                for (option in HistoryRange.entries) {
                    FilterChip(
                        selected = option == range,
                        onClick = { range = option },
                        label = { Text(option.query) },
                    )
                }
            }
            Spacer(modifier = Modifier.height(8.dp))
        }

        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            FilterChip(
                selected = !showUsage && !showModels,
                onClick = {
                    showUsage = false
                    showModels = false
                },
                label = { Text(stringResource(R.string.history_tab_remaining)) },
            )
            FilterChip(
                selected = showUsage,
                onClick = {
                    showUsage = true
                    showModels = false
                },
                label = { Text(stringResource(R.string.history_tab_usage)) },
            )
            FilterChip(
                selected = showModels,
                onClick = {
                    showUsage = false
                    showModels = true
                },
                label = { Text(stringResource(R.string.history_tab_models)) },
            )
        }
        Spacer(modifier = Modifier.height(10.dp))

        if (showModels) {
            ModelBreakdownSection(
                snapshot = account.latest,
                accent = accent,
            )
            return@Column
        }

        Text(
            text = when (val current = viewState) {
                HistoryViewState.Loading -> stringResource(R.string.loading)
                is HistoryViewState.Ready -> {
                    val count = current.chart.okCount
                    pluralStringResource(R.plurals.history_readings, count, count, range.label)
                }
                HistoryViewState.Empty -> stringResource(R.string.history_no_readings, range.label)
                is HistoryViewState.Error -> ""
            },
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Spacer(modifier = Modifier.height(12.dp))

        when (val current = viewState) {
            HistoryViewState.Loading -> ChartPlaceholder { CircularProgressIndicator() }

            is HistoryViewState.Ready -> {
                val chart = current.chart
                val usageChart = current.usageChart
                val vibeChart = current.vibeChart
                val usageSelected = showUsage && usageChart != null
                if (showUsage && usageChart == null) {
                    ChartPlaceholder {
                        Text(
                            text = stringResource(R.string.history_no_usage),
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    return@Column
                }
                val primary = if (usageSelected) usageChart!!.toHistoryChartData() else chart
                if (vibeChart != null) {
                    Text(
                        text = stringResource(R.string.history_api_budget),
                        style = MaterialTheme.typography.titleSmall,
                        color = accent,
                    )
                    Spacer(modifier = Modifier.height(8.dp))
                }
                Text(
                    text = Format.value(primary.latestValue, primary.unit),
                    style = MaterialTheme.typography.headlineMedium,
                    fontWeight = FontWeight.Bold,
                    color = accent,
                )
                Text(
                    text = if (usageSelected) stringResource(R.string.history_used_latest) else stringResource(R.string.history_remaining_latest),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                if (usageSelected && usageChart != null) {
                    Spacer(modifier = Modifier.height(8.dp))
                    UsageStats(usage = usageChart, accent = accent)
                }
                Spacer(modifier = Modifier.height(12.dp))
                HistoryChart(
                    data = primary,
                    accent = accent,
                    modifier = Modifier.fillMaxWidth().height(220.dp),
                    valueLabel = if (usageSelected) stringResource(R.string.history_value_used) else stringResource(R.string.history_value_remaining),
                )
                if (vibeChart != null) {
                    Spacer(modifier = Modifier.height(24.dp))
                    Text(
                        text = stringResource(R.string.history_vibe_budget),
                        style = MaterialTheme.typography.titleSmall,
                        color = accent,
                    )
                    Spacer(modifier = Modifier.height(8.dp))
                    HistoryChart(
                        data = vibeChart,
                        accent = accent.copy(alpha = 0.7f),
                        modifier = Modifier.fillMaxWidth().height(220.dp),
                    )
                }
            }

            HistoryViewState.Empty -> ChartPlaceholder {
                Text(
                    text = stringResource(R.string.history_no_snapshots),
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }

            is HistoryViewState.Error -> ChartPlaceholder {
                Text(
                    text = current.message,
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.error,
                )
            }
        }
    }
}

@Composable
private fun UsageStats(usage: UsageChartData, accent: androidx.compose.ui.graphics.Color) {
    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
        StatRow(
            label = stringResource(R.string.history_total_used),
            value = Format.value(usage.totalUsed, usage.unit),
            accent = accent,
        )
        StatRow(
            label = stringResource(R.string.history_burn_rate),
            value = Format.rate(usage.avgDailyUsage, usage.unit),
            accent = accent,
        )
        usage.daysUntilExhaustion?.let { days ->
            StatRow(
                label = stringResource(R.string.history_days_left),
                value = Format.daysRemaining(days),
                accent = accent,
            )
        }
    }
}

@Composable
private fun StatRow(label: String, value: String, accent: androidx.compose.ui.graphics.Color) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Text(
            text = label,
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Text(
            text = value,
            style = MaterialTheme.typography.bodySmall,
            fontWeight = FontWeight.SemiBold,
            color = accent,
        )
    }
}

@Composable
private fun ChartPlaceholder(content: @Composable () -> Unit) {
    Box(
        modifier = Modifier.fillMaxWidth().height(220.dp),
        contentAlignment = Alignment.Center,
    ) { content() }
}

private fun ApiClient.HistoryOutcome.toViewState(context: android.content.Context): HistoryViewState = when (this) {
    is ApiClient.HistoryOutcome.Success ->
        history.toChartData()?.let { chart ->
            HistoryViewState.Ready(
                chart = chart,
                vibeChart = history.toVibeChartData(),
                usageChart = history.toUsageChartData(),
            )
        } ?: HistoryViewState.Empty

    ApiClient.HistoryOutcome.Unauthorized ->
        HistoryViewState.Error(context.getString(R.string.history_error_reauth))

    ApiClient.HistoryOutcome.Throttled ->
        HistoryViewState.Error(context.getString(R.string.history_error_throttled))

    is ApiClient.HistoryOutcome.Unreachable ->
        HistoryViewState.Error(context.getString(R.string.history_error_unreachable, reason))

    is ApiClient.HistoryOutcome.Invalid ->
        HistoryViewState.Error(context.getString(R.string.history_error_invalid, detail))
}
