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
import com.llmstats.android.domain.Format
import com.llmstats.android.domain.PlanRecommendation
import com.llmstats.android.domain.PlanRecommendationResponse
import com.llmstats.android.theme.DashboardColors
import com.llmstats.android.theme.LocalDarkTheme

private val PlanCardShape = RoundedCornerShape(16.dp)
private val PlanDotShape = CircleShape
private val SavingsColor = Color(0xFF16A34A)

private sealed interface PlanViewState {
    data object Loading : PlanViewState
    data class Ready(val response: PlanRecommendationResponse) : PlanViewState
    data object Error : PlanViewState
}

/**
 * 90-day subscription vs PAYG analysis: compares average monthly spend per
 * provider with available subscription plans and highlights potential savings.
 */
@Composable
fun PlanRecommendationScreen(
    loader: AnalyticsLoader,
    modifier: Modifier = Modifier,
) {
    var viewState by remember { mutableStateOf<PlanViewState>(PlanViewState.Loading) }
    val requestSeq = remember { intArrayOf(0) }

    LaunchedEffect(loader) {
        requestSeq[0] += 1
        val seq = requestSeq[0]
        viewState = PlanViewState.Loading
        val response = loader.loadPlanRecommendation()
        if (seq == requestSeq[0]) {
            viewState = if (response == null) {
                PlanViewState.Error
            } else {
                PlanViewState.Ready(response)
            }
        }
    }

    Column(modifier = modifier.fillMaxWidth()) {
        when (val current = viewState) {
            PlanViewState.Loading -> {
                Box(
                    modifier = Modifier.fillMaxWidth().padding(vertical = 32.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    CircularProgressIndicator()
                }
            }

            PlanViewState.Error -> {
                Text(
                    text = stringResource(R.string.plan_load_error),
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }

            is PlanViewState.Ready -> {
                val recommendations = current.response.recommendations
                    .filter { it.provider.isNotBlank() }
                if (recommendations.isEmpty()) {
                    Text(
                        text = stringResource(R.string.plan_no_plans),
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                } else {
                    PlanSavingsSummary(recommendations)
                    Spacer(modifier = Modifier.height(12.dp))
                    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                        for (recommendation in recommendations) {
                            PlanRecommendationCard(recommendation)
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun PlanSavingsSummary(recommendations: List<PlanRecommendation>) {
    val totalSavings = recommendations
        .filter { it.action == "switch" && it.potentialSavings > 0.0 }
        .sumOf { it.potentialSavings }

    Card(
        modifier = Modifier.fillMaxWidth(),
        shape = PlanCardShape,
        colors = CardDefaults.cardColors(
            containerColor = DashboardColors.cardColor(LocalDarkTheme.current),
        ),
    ) {
        Column(modifier = Modifier.padding(16.dp)) {
            Text(
                text = stringResource(R.string.plan_title),
                style = MaterialTheme.typography.labelLarge,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Spacer(modifier = Modifier.height(4.dp))
            Row(verticalAlignment = Alignment.Bottom) {
                Text(
                    text = "$" + Format.fixed(totalSavings, 2),
                    style = MaterialTheme.typography.headlineMedium,
                    fontWeight = FontWeight.Bold,
                    color = if (totalSavings > 0.0) {
                        SavingsColor
                    } else {
                        MaterialTheme.colorScheme.onSurfaceVariant
                    },
                )
                Spacer(modifier = Modifier.width(8.dp))
                Text(
                    text = stringResource(R.string.plan_savings_per_month),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
    }
}

@Composable
private fun PlanRecommendationCard(recommendation: PlanRecommendation) {
    val canSwitch = recommendation.action == "switch"
    val accent = DashboardColors.providerColor(recommendation.provider)
    val actionColor = if (canSwitch) SavingsColor else MaterialTheme.colorScheme.onSurfaceVariant

    Card(
        modifier = Modifier.fillMaxWidth(),
        shape = PlanCardShape,
        colors = CardDefaults.cardColors(
            containerColor = DashboardColors.cardColor(LocalDarkTheme.current),
        ),
    ) {
        Column(modifier = Modifier.padding(12.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Box(
                    modifier = Modifier
                        .size(10.dp)
                        .clip(PlanDotShape)
                        .background(accent),
                )
                Spacer(modifier = Modifier.width(8.dp))
                Text(
                    text = recommendation.planName,
                    style = MaterialTheme.typography.titleSmall,
                    modifier = Modifier.weight(1f),
                )
                Text(
                    text = if (canSwitch) stringResource(R.string.plan_switch) else stringResource(R.string.plan_stay_payg),
                    style = MaterialTheme.typography.labelSmall,
                    fontWeight = FontWeight.SemiBold,
                    color = actionColor,
                )
            }
            Spacer(modifier = Modifier.height(8.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                PlanValue(
                    label = stringResource(R.string.plan_avg_monthly_spend),
                    value = "$" + Format.fixed(recommendation.currentAvgMonthlySpend, 2),
                    valueColor = MaterialTheme.colorScheme.onSurface,
                )
                PlanValue(
                    label = stringResource(R.string.plan_cost),
                    value = "$" + Format.fixed(recommendation.planCost, 2),
                    valueColor = MaterialTheme.colorScheme.onSurface,
                )
            }
            Spacer(modifier = Modifier.height(8.dp))
            PlanValue(
                label = stringResource(R.string.plan_potential_savings),
                value = "$" + Format.fixed(recommendation.potentialSavings, 2),
                valueColor = actionColor,
            )
            if (recommendation.message.isNotBlank()) {
                Spacer(modifier = Modifier.height(6.dp))
                Text(
                    text = recommendation.message,
                    style = MaterialTheme.typography.bodySmall,
                    color = actionColor,
                )
            }
        }
    }
}

@Composable
private fun PlanValue(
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
