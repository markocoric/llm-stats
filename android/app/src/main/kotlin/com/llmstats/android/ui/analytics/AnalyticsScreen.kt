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
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.llmstats.android.data.RenderState
import com.llmstats.android.data.summaryOrNull
import com.llmstats.android.domain.Format
import com.llmstats.android.domain.ProviderCatalog
import com.llmstats.android.domain.ProviderUsage
import com.llmstats.android.domain.Summary
import com.llmstats.android.theme.DashboardColors
import com.llmstats.android.theme.LocalDarkTheme
import kotlin.math.roundToInt

private val CardShape = RoundedCornerShape(16.dp)
private val DotShape = CircleShape

/**
 * Cross-provider 24h spend overview.
 *
 * Providers report different units (USD, percent, tokens); only monetary
 * `usage_24h_usd` values are comparable, so the server aggregates those into
 * `total_usage_24h_usd` and `provider_usage_24h` and this screen renders them.
 * When no account reports monetary spend the total falls back to an explanatory
 * message instead of a misleading `$0.00`.
 */
@Composable
fun AnalyticsScreen(
    modifier: Modifier = Modifier,
    state: RenderState,
) {
    val summary = state.summaryOrNull
    Column(
        modifier = modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 16.dp, vertical = 12.dp),
    ) {
        if (summary == null) {
            Text(
                text = "No data yet.",
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            return@Column
        }

        TotalSpend(summary)
        Spacer(modifier = Modifier.height(16.dp))
        ProviderUsageList(summary)
    }
}

@Composable
private fun TotalSpend(summary: Summary) {
    val total = summary.totalUsage24hUsd?.takeIf { it.isFinite() && it > 0.0 }
    Card(
        modifier = Modifier.fillMaxWidth(),
        shape = CardShape,
        colors = CardDefaults.cardColors(
            containerColor = DashboardColors.cardColor(LocalDarkTheme.current),
        ),
    ) {
        Column(modifier = Modifier.padding(16.dp)) {
            Text(
                text = "Total 24h Spend",
                style = MaterialTheme.typography.labelLarge,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Spacer(modifier = Modifier.height(4.dp))
            if (total == null) {
                Text(
                    text = "No spend data available",
                    style = MaterialTheme.typography.titleMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            } else {
                Text(
                    text = "$" + Format.fixed(total, 2),
                    style = MaterialTheme.typography.headlineLarge,
                    fontWeight = FontWeight.Bold,
                )
            }
        }
    }
}

@Composable
private fun ProviderUsageList(summary: Summary) {
    val total = summary.totalUsage24hUsd?.takeIf { it.isFinite() && it > 0.0 }
    val providers = summary.providerUsage24h
        .filter { it.usageUsd.isFinite() && it.usageUsd > 0.0 }
        .sortedWith(
            compareByDescending<ProviderUsage> { it.usageUsd }
                .thenBy { it.provider },
        )

    if (providers.isEmpty()) return

    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
        for (entry in providers) {
            ProviderUsageCard(entry = entry, total = total)
        }
    }
}

@Composable
private fun ProviderUsageCard(entry: ProviderUsage, total: Double?) {
    val accent = DashboardColors.providerColor(entry.provider)
    val fraction = if (total != null && total > 0.0) {
        (entry.usageUsd / total).toFloat().coerceIn(0f, 1f)
    } else {
        0f
    }
    val percent = (fraction * 100f).roundToInt()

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
                        text = "$" + Format.fixed(entry.usageUsd, 2),
                        style = MaterialTheme.typography.titleSmall,
                        fontWeight = FontWeight.SemiBold,
                    )
                }
                Spacer(modifier = Modifier.height(2.dp))
                Text(
                    text = "$percent% of 24h spend",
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
            }
        }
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
