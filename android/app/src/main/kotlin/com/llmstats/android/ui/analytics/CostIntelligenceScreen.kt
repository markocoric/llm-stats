package com.llmstats.android.ui.analytics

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
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.CircularProgressIndicator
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.llmstats.android.R
import com.llmstats.android.data.AnalyticsLoader
import com.llmstats.android.domain.CostIntelligenceResponse
import com.llmstats.android.domain.Format
import com.llmstats.android.domain.ProviderCatalog
import com.llmstats.android.domain.ProviderCostComparison
import com.llmstats.android.theme.DashboardColors
import com.llmstats.android.theme.LocalDarkTheme

private val CostCardShape = RoundedCornerShape(16.dp)
private val CostDotShape = CircleShape
private val GoodStatusColor = Color(0xFF16A34A)

private sealed interface CostViewState {
    data object Loading : CostViewState
    data class Ready(val response: CostIntelligenceResponse) : CostViewState
    data object Error : CostViewState
}

/**
 * 30-day provider cost intelligence: effective cost per 1M tokens compared with
 * reference market pricing, plus savings recommendations.
 */
@Composable
fun CostIntelligenceScreen(
    loader: AnalyticsLoader,
    modifier: Modifier = Modifier,
) {
    var viewState by remember { mutableStateOf<CostViewState>(CostViewState.Loading) }
    val requestSeq = remember { intArrayOf(0) }

    LaunchedEffect(loader) {
        requestSeq[0] += 1
        val seq = requestSeq[0]
        viewState = CostViewState.Loading
        val response = loader.loadCostIntelligence()
        if (seq == requestSeq[0]) {
            viewState = if (response == null) {
                CostViewState.Error
            } else {
                CostViewState.Ready(response)
            }
        }
    }

    Column(modifier = modifier.fillMaxWidth()) {
        when (val current = viewState) {
            CostViewState.Loading -> {
                Box(
                    modifier = Modifier.fillMaxWidth().padding(vertical = 32.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    CircularProgressIndicator()
                }
            }

            CostViewState.Error -> {
                Text(
                    text = stringResource(R.string.cost_load_error),
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }

            is CostViewState.Ready -> {
                val response = current.response
                val providers = response.providers
                    .filter { it.name.isNotBlank() }
                    .sortedWith(
                        compareByDescending<ProviderCostComparison> { it.yourCostPerM }
                            .thenBy { it.name },
                    )
                if (providers.isEmpty()) {
                    Text(
                        text = stringResource(R.string.cost_no_data),
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                } else {
                    CostRecommendations(providers)
                    CostSummary(response)
                    Spacer(modifier = Modifier.height(12.dp))
                    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                        for (provider in providers) {
                            ProviderCostCard(provider)
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun CostRecommendations(providers: List<ProviderCostComparison>) {
    val recommendations = providers.filter { !it.recommendation.isNullOrBlank() }
    if (recommendations.isEmpty()) return

    Card(
        modifier = Modifier.fillMaxWidth(),
        shape = CostCardShape,
        colors = CardDefaults.cardColors(
            containerColor = DashboardColors.cardColor(LocalDarkTheme.current),
        ),
    ) {
        Column(
            modifier = Modifier.padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text(
                text = stringResource(R.string.cost_recommendations),
                style = MaterialTheme.typography.titleSmall,
                fontWeight = FontWeight.SemiBold,
            )
            for (provider in recommendations) {
                val message = provider.recommendation ?: continue
                val expensive = provider.status == "expensive"
                Text(
                    text = "${ProviderCatalog.title(provider.name)}: $message",
                    style = MaterialTheme.typography.bodySmall,
                    color = if (expensive) {
                        MaterialTheme.colorScheme.error
                    } else {
                        GoodStatusColor
                    },
                )
            }
        }
    }
    Spacer(modifier = Modifier.height(12.dp))
}

@Composable
private fun CostSummary(response: CostIntelligenceResponse) {
    Card(
        modifier = Modifier.fillMaxWidth(),
        shape = CostCardShape,
        colors = CardDefaults.cardColors(
            containerColor = DashboardColors.cardColor(LocalDarkTheme.current),
        ),
    ) {
        Column(modifier = Modifier.padding(16.dp)) {
            Text(
                text = stringResource(R.string.cost_30_day_spend),
                style = MaterialTheme.typography.labelLarge,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Spacer(modifier = Modifier.height(4.dp))
            Row(verticalAlignment = Alignment.Bottom) {
                Text(
                    text = "$" + Format.fixed(response.totalSpend, 2),
                    style = MaterialTheme.typography.headlineMedium,
                    fontWeight = FontWeight.Bold,
                )
                Spacer(modifier = Modifier.width(8.dp))
                Text(
                    text = stringResource(R.string.analytics_tokens_count, Format.compactTokens(response.totalTokens)),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
    }
}

@Composable
private fun ProviderCostCard(provider: ProviderCostComparison) {
    val accent = DashboardColors.providerColor(provider.name)
    val expensive = provider.status == "expensive"
    val statusColor = if (expensive) MaterialTheme.colorScheme.error else GoodStatusColor

    Card(
        modifier = Modifier.fillMaxWidth(),
        shape = CostCardShape,
        colors = CardDefaults.cardColors(
            containerColor = DashboardColors.cardColor(LocalDarkTheme.current),
        ),
    ) {
        Column(modifier = Modifier.padding(12.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Box(
                    modifier = Modifier
                        .size(10.dp)
                        .clip(CostDotShape)
                        .background(accent),
                )
                Spacer(modifier = Modifier.width(8.dp))
                Text(
                    text = ProviderCatalog.title(provider.name),
                    style = MaterialTheme.typography.titleSmall,
                    modifier = Modifier.weight(1f),
                )
                Text(
                    text = if (expensive) stringResource(R.string.cost_status_expensive) else stringResource(R.string.cost_status_good),
                    style = MaterialTheme.typography.labelSmall,
                    fontWeight = FontWeight.SemiBold,
                    color = statusColor,
                )
            }
            Spacer(modifier = Modifier.height(8.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                CostValue(
                    label = stringResource(R.string.cost_your_cost_per_m),
                    value = "$" + Format.fixed(provider.yourCostPerM, 2),
                    valueColor = statusColor,
                )
                CostValue(
                    label = stringResource(R.string.cost_market_avg_per_m),
                    value = "$" + Format.fixed(provider.marketAvgPerM, 2),
                    valueColor = MaterialTheme.colorScheme.onSurface,
                )
            }
            if (!provider.recommendation.isNullOrBlank()) {
                Spacer(modifier = Modifier.height(6.dp))
                Text(
                    text = provider.recommendation.orEmpty(),
                    style = MaterialTheme.typography.bodySmall,
                    color = statusColor,
                )
            }
        }
    }
}

@Composable
private fun CostValue(
    label: String,
    value: String,
    valueColor: Color,
) {
    Column {
        Text(
            text = label,
            style = MaterialTheme.typography.labelSmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Text(
            text = value,
            style = MaterialTheme.typography.bodyMedium,
            fontWeight = FontWeight.SemiBold,
            color = valueColor,
        )
    }
}
