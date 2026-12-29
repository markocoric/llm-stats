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
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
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
            viewState = outcome.toViewState()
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
                label = { Text("Remaining") },
            )
            FilterChip(
                selected = showUsage,
                onClick = {
                    showUsage = true
                    showModels = false
                },
                label = { Text("Usage") },
            )
            FilterChip(
                selected = showModels,
                onClick = {
                    showUsage = false
                    showModels = true
                },
                label = { Text("Models") },
            )
        }
        Spacer(modifier = Modifier.height(10.dp))

        if (showModels) {
            ModelBreakdownSection(
                modelUsage = account.latest?.modelUsage.orEmpty(),
                accent = accent,
            )
            return@Column
        }

        Text(
            text = when (val current = viewState) {
                HistoryViewState.Loading -> "Loading…"
                is HistoryViewState.Ready -> {
                    val count = current.chart.okCount
                    "$count reading${if (count == 1) "" else "s"} · ${range.label}"
                }
                HistoryViewState.Empty -> "No readings · ${range.label}"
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
                            text = "No usage readings in this range yet.",
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    return@Column
                }
                val primary = if (usageSelected) usageChart!!.toHistoryChartData() else chart
                if (vibeChart != null) {
                    Text(
                        text = "API Budget",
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
                    text = if (usageSelected) "used · latest reading" else "remaining · latest reading",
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
                    valueLabel = if (usageSelected) "used" else "remaining",
                )
                if (vibeChart != null) {
                    Spacer(modifier = Modifier.height(24.dp))
                    Text(
                        text = "Vibe Code Budget",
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
                    text = "No successful snapshots in this range yet.",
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
            label = "Total Used",
            value = Format.value(usage.totalUsed, usage.unit),
            accent = accent,
        )
        StatRow(
            label = "Burn Rate",
            value = Format.rate(usage.avgDailyUsage, usage.unit),
            accent = accent,
        )
        usage.daysUntilExhaustion?.let { days ->
            StatRow(
                label = "Days Left",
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

private fun ApiClient.HistoryOutcome.toViewState(): HistoryViewState = when (this) {
    is ApiClient.HistoryOutcome.Success ->
        history.toChartData()?.let { chart ->
            HistoryViewState.Ready(
                chart = chart,
                vibeChart = history.toVibeChartData(),
                usageChart = history.toUsageChartData(),
            )
        } ?: HistoryViewState.Empty

    ApiClient.HistoryOutcome.Unauthorized ->
        HistoryViewState.Error("Access token rejected. Update it in Settings.")

    ApiClient.HistoryOutcome.Throttled ->
        HistoryViewState.Error("Refresh throttled. Try again in a moment.")

    is ApiClient.HistoryOutcome.Unreachable ->
        HistoryViewState.Error("Server unreachable ($reason).")

    is ApiClient.HistoryOutcome.Invalid ->
        HistoryViewState.Error("Server response unusable: $detail")
}
