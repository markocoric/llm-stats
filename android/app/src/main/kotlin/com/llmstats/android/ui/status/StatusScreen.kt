package com.llmstats.android.ui.status

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowForward
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.llmstats.android.R
import com.llmstats.android.data.RenderState
import com.llmstats.android.data.SettingsStore
import com.llmstats.android.data.summaryOrNull
import com.llmstats.android.domain.AccountSummary
import com.llmstats.android.domain.Format
import com.llmstats.android.domain.ProviderCatalog
import com.llmstats.android.domain.QuotaWindow
import com.llmstats.android.domain.Snapshot
import com.llmstats.android.domain.planLabel
import com.llmstats.android.domain.warningSubject
import com.llmstats.android.theme.DashboardColors
import java.time.Instant
import com.llmstats.android.theme.LocalDarkTheme
import com.llmstats.android.theme.dashboardWarnColor

private val CardShape = RoundedCornerShape(16.dp)
private val DotShape = CircleShape

// Bottom clearance matching the fixed footer (buttons + note). Keeps the last
// list rows scrollable above the footer instead of ending under it.
private val ListFooterClearance = 96.dp

/**
 * Every account, grouped by provider, warnings first — the "opened" half of the
 * product, mirroring the web dashboard.
 *
 * Colour pattern is copied from `server/web/assets/styles.css`: a neutral card
 * with a 3dp left border in the provider's accent, a small accent dot next to the
 * group title and the account label, and a progress bar in that same accent.
 * Warning/error states tint the card but keep the provider stripe, exactly as the
 * dashboard does. Rows stay real text so TalkBack and large font scales work.
 *
 * Tapping a card opens that account's history chart; [onAccountClick] belongs to
 * the caller (AppRoot), which owns the back stack and the selected account.
 * Pulling the list down (or the Retry button on an error banner) calls
 * [onRefresh]; [isRefreshing] comes from the repository, which knows when a fetch
 * is in flight or pending, and keeps the spinner honest.
 */
@Composable
fun StatusScreen(
    modifier: Modifier = Modifier,
    state: RenderState,
    settings: SettingsStore,
    focusAccountId: String?,
    isRefreshing: Boolean,
    onRefresh: () -> Unit,
    onOpenAnalytics: () -> Unit,
    onOpenSettings: () -> Unit,
    onAccountClick: (AccountSummary) -> Unit,
) {
    val summary = state.summaryOrNull

    Column(modifier = modifier.fillMaxSize()) {
        Banner(state = state, onRetry = onRefresh)

        // Wraps the list rather than one of its rows: pull-to-refresh needs a
        // scrollable descendant, and the empty state is a list with one item so
        // the gesture works there too. Weight lets the list take all remaining
        // height, so the action buttons below always stay on screen.
        PullToRefreshBox(
            isRefreshing = isRefreshing,
            onRefresh = onRefresh,
            modifier = Modifier
                .weight(1f)
                .fillMaxWidth(),
        ) {
            LazyColumn(
                modifier = Modifier.fillMaxSize(),
                contentPadding = PaddingValues(bottom = ListFooterClearance),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                if (summary == null || summary.accounts.isEmpty()) {
                    item(key = "empty") {
                        Text(
                            text = stringResource(R.string.status_empty),
                            style = MaterialTheme.typography.bodyMedium,
                            modifier = Modifier.padding(vertical = 12.dp),
                        )
                    }
                } else {
                    val groups = summary.accounts
                        .groupBy { it.provider }
                        .let { grouped ->
                            ProviderCatalog.sortedProviders(
                                grouped.keys,
                                settings.current.customProviderOrder,
                            ).mapNotNull { provider ->
                                grouped[provider]?.let { provider to it }
                            }
                        }

                    for ((provider, accounts) in groups) {
                        item(key = "header-$provider") {
                            ProviderHeader(provider = provider, count = accounts.size)
                        }
                        items(accounts.sortedBy { it.sortOrder }, key = { it.id }) { account ->
                            AccountCard(
                                account = account,
                                highlighted = account.id == focusAccountId,
                                onAccountClick = onAccountClick,
                            )
                        }
                    }

                    item(key = "footer") {
                        Text(
                            text = stringResource(
                                R.string.status_totals_synced,
                                summary.totalsByCurrency.entries
                                    .sortedBy { it.key }
                                    .joinToString(" · ") { Format.compactCurrency(it.value, it.key) }
                                    .ifBlank { "—" },
                                Format.relative(summary.generatedAt),
                            ),
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.padding(top = 8.dp, bottom = 12.dp),
                        )
                    }
                }
            }
        }

        // Fixed footer below the scrolling list: the buttons are always reachable
        // regardless of how many accounts are loaded.
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(top = 12.dp),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Button(
                onClick = onRefresh,
                modifier = Modifier.weight(1f),
                enabled = !isRefreshing,
            ) {
                if (isRefreshing) {
                    CircularProgressIndicator(
                        modifier = Modifier.size(16.dp),
                        color = MaterialTheme.colorScheme.onPrimary,
                        strokeWidth = 2.dp,
                    )
                    Spacer(modifier = Modifier.width(8.dp))
                }
                Text(stringResource(R.string.refresh))
            }

            OutlinedButton(
                onClick = onOpenAnalytics,
                modifier = Modifier.weight(1f),
            ) {
                Text(stringResource(R.string.analytics_title))
            }

            OutlinedButton(
                onClick = onOpenSettings,
                modifier = Modifier.weight(1f),
            ) {
                Text(stringResource(R.string.settings))
            }
        }

        Text(
            text = stringResource(R.string.status_footer_note),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            textAlign = TextAlign.Center,
            modifier = Modifier
                .fillMaxWidth()
                .padding(top = 8.dp, bottom = 16.dp),
        )
    }
}

/** Mirrors `.provider-head`: accent dot, provider name, account count. */
@Composable
private fun ProviderHeader(provider: String, count: Int) {
    val accent = DashboardColors.providerColor(provider)
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = Modifier.padding(top = 6.dp),
    ) {
        ProviderIcon(
            provider = provider,
            accent = accent,
            size = 16.dp,
            contentDescription = null,
        )
        Spacer(modifier = Modifier.width(8.dp))
        Text(
            text = ProviderCatalog.title(provider),
            style = MaterialTheme.typography.titleMedium,
            fontWeight = FontWeight.SemiBold,
        )
        Spacer(modifier = Modifier.width(8.dp))
        Text(
            text = count.toString(),
            style = MaterialTheme.typography.labelSmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier
                .clip(RoundedCornerShape(50))
                .background(MaterialTheme.colorScheme.surfaceVariant)
                .padding(horizontal = 7.dp, vertical = 2.dp),
        )
    }
}

/**
 * Provider glyph from devicons.io, tinted with the provider accent.
 * Unknown providers keep the dashboard's accent dot fallback.
 */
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

@Composable
private fun Banner(state: RenderState, onRetry: () -> Unit) {
    val message = when (state) {
        is RenderState.Reauth -> stringResource(R.string.status_reauth)
        is RenderState.Unreachable ->
            stringResource(R.string.status_unreachable, state.reason)
        is RenderState.Invalid -> stringResource(R.string.status_invalid, state.detail)
        is RenderState.Stale -> stringResource(R.string.status_stale, state.detail)
        RenderState.NotConfigured -> stringResource(R.string.status_not_configured)
        else -> null
    } ?: return

    // Only a transport or payload failure is worth retrying here. A rejected token
    // needs Settings, and Stale/NotConfigured already have their own remedy.
    val retryable = state is RenderState.Unreachable || state is RenderState.Invalid

    Card(
        modifier = Modifier
            .fillMaxWidth()
            .padding(bottom = 10.dp),
        shape = CardShape,
        colors = CardDefaults.cardColors(
            containerColor = DashboardColors.cardColor(LocalDarkTheme.current),
        ),
    ) {
        Column(modifier = Modifier.padding(12.dp)) {
            Text(
                text = message,
                style = MaterialTheme.typography.bodySmall,
            )
            if (retryable) {
                Spacer(modifier = Modifier.height(8.dp))
                Button(onClick = onRetry) { Text(stringResource(R.string.retry)) }
            }
        }
    }
}

@Composable
private fun AccountCard(
    account: AccountSummary,
    highlighted: Boolean,
    onAccountClick: (AccountSummary) -> Unit,
) {
    val snapshot = account.latest
    val darkTheme = LocalDarkTheme.current
    val accent = DashboardColors.providerColor(account.provider)
    val warning = account.isWarning
    val error = snapshot != null && !snapshot.isOK

    // `.card.warning` uses a 6% warn tint; `.card.error` a danger-tinted border.
    // Both keep `border-left-color: var(--provider)` from the dashboard.
    val containerColor = when {
        warning -> DashboardColors.warningCardColor(darkTheme)
        else -> DashboardColors.cardColor(darkTheme)
    }
    val outlineColor = when {
        error -> MaterialTheme.colorScheme.error.copy(alpha = 0.45f)
        highlighted -> accent.copy(alpha = 0.7f)
        else -> MaterialTheme.colorScheme.outline
    }

    Card(
        modifier = Modifier
            .fillMaxWidth()
            // Clip before clickable so the ripple respects the rounded shape;
            // the border is drawn last, on top, exactly as on the web card.
            .clip(CardShape)
            .clickable { onAccountClick(account) }
            .border(
                width = if (highlighted) 2.dp else 1.dp,
                color = outlineColor,
                shape = CardShape,
            ),
        shape = CardShape,
        colors = CardDefaults.cardColors(containerColor = containerColor),
    ) {
        // Intrinsic height gives the stripe the full card height, like CSS
        // `border-left: 3px`.
        Row(
            modifier = Modifier
                .height(IntrinsicSize.Min)
                .clip(CardShape),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(
                modifier = Modifier
                    .width(3.dp)
                    .fillMaxHeight()
                    .background(accent),
            )
            Column(
                modifier = Modifier
                    .weight(1f)
                    .padding(12.dp),
            ) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    ProviderIcon(
                        provider = account.provider,
                        accent = accent,
                        size = 14.dp,
                        contentDescription = ProviderCatalog.title(account.provider),
                    )
                    Spacer(modifier = Modifier.width(10.dp))
                    Column {
                        Text(account.label, style = MaterialTheme.typography.titleSmall)
                        account.planLabel?.let {
                            Text(
                                text = it,
                                style = MaterialTheme.typography.labelSmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                    }
                }

                if (snapshot == null) {
                    Text(
                        text = stringResource(R.string.status_no_data_yet),
                        style = MaterialTheme.typography.bodySmall,
                        modifier = Modifier.padding(top = 8.dp),
                    )
                    return@Column
                }

                if (!snapshot.isOK) {
                    Text(
                        // The server already truncates and redacts this text; it is
                        // rendered as plain text, never as markup.
                        text = snapshot.errorMessage ?: stringResource(R.string.status_provider_error),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.error,
                        modifier = Modifier.padding(top = 8.dp),
                    )
                    return@Column
                }

                PrimaryLine(snapshot, accent, warning)
                WindowLines(snapshot, accent, warning)
                SecondaryLine(snapshot)
                ResetLine(snapshot)
                RateLimitLine(snapshot)
                if (warning) {
                    Text(
                        text = "⚠ " + (account.warningSubject ?: stringResource(R.string.status_warning_default)),
                        style = MaterialTheme.typography.bodySmall,
                        color = dashboardWarnColor(),
                        modifier = Modifier.padding(top = 6.dp),
                    )
                }
            }
            // The card opens this account's history; the arrow says so before the
            // tap. Ripple and the click target stay on the Card itself.
            Icon(
                imageVector = Icons.AutoMirrored.Filled.ArrowForward,
                contentDescription = stringResource(R.string.status_view_history),
                tint = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier
                    .padding(end = 12.dp)
                    .size(20.dp),
            )
        }
    }
}

@Composable
private fun PrimaryLine(snapshot: Snapshot, accent: Color, warning: Boolean) {
    val primary = snapshot.remaining?.let { Format.value(it, snapshot.unit) } ?: "—"
    val description = stringResource(R.string.status_remaining_description, snapshot.unit, primary)

    Row(modifier = Modifier.padding(top = 8.dp)) {
        Text(
            text = primary,
            style = MaterialTheme.typography.headlineSmall,
            fontWeight = FontWeight.Bold,
            // Announce the meaning, not just the number.
            modifier = Modifier.semantics { contentDescription = description },
        )
        snapshot.limitTotal?.let { total ->
            Text(
                text = " / ${Format.value(total, snapshot.unit)}",
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
    ProgressBar(snapshot, accent, warning)
}

/** `.bar > span` gradient in the provider colour, warn-coloured on warnings. */
@Composable
private fun ProgressBar(snapshot: Snapshot, accent: Color, warning: Boolean) {
    val total = snapshot.limitTotal?.takeIf { it.isFinite() && it > 0 } ?: return
    val remaining = snapshot.remaining?.takeIf { it.isFinite() } ?: return
    val fraction = (remaining / total).toFloat().coerceIn(0f, 1f)
    val barColor = if (warning) dashboardWarnColor() else accent

    Box(
        modifier = Modifier
            .padding(top = 6.dp)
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
                        listOf(barColor.copy(alpha = 0.78f), barColor),
                    ),
                ),
        )
    }
}

@Composable
private fun WindowLines(snapshot: Snapshot, accent: Color, warning: Boolean) {
    if (snapshot.windows.isEmpty()) return
    Column(modifier = Modifier.padding(top = 6.dp)) {
        for (window in snapshot.windows) {
            val value = window.remaining?.let { Format.value(it, window.unit) } ?: "—"
            val reset = window.resetAt?.let { Format.reset(it) }?.takeIf { it != "reset unknown" }
            val total = window.limitTotal

            Text(
                text = buildString {
                    append(window.label)
                    append(": ")
                    append(value)
                    if (total != null) {
                        append(" / ")
                        append(Format.value(total, window.unit))
                    }
                    if (reset != null) {
                        append("  ·  ")
                        append(reset)
                    }
                },
                style = MaterialTheme.typography.bodySmall,
            )

            WindowProgressBar(window, accent, warning)
        }
    }
}

@Composable
private fun WindowProgressBar(window: QuotaWindow, accent: Color, warning: Boolean) {
    val total = window.limitTotal?.takeIf { it.isFinite() && it > 0 } ?: return
    val remaining = window.remaining?.takeIf { it.isFinite() } ?: return
    val fraction = (remaining / total).toFloat().coerceIn(0f, 1f)
    val barColor = if (warning) dashboardWarnColor() else accent

    Box(
        modifier = Modifier
            .padding(top = 4.dp, bottom = 8.dp)
            .fillMaxWidth()
            .height(4.dp)
            .clip(RoundedCornerShape(2.dp))
            .background(DashboardColors.trackColor(LocalDarkTheme.current)),
    ) {
        Box(
            modifier = Modifier
                .fillMaxWidth(fraction)
                .fillMaxHeight()
                .clip(RoundedCornerShape(2.dp))
                .background(
                    Brush.horizontalGradient(
                        listOf(barColor.copy(alpha = 0.78f), barColor),
                    ),
                ),
        )
    }
}

@Composable
private fun SecondaryLine(snapshot: Snapshot) {
    val balance = snapshot.secondaryBalance ?: return
    Text(
        text = Format.secondary(balance, snapshot.secondaryLabel, snapshot.unit),
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.padding(top = 4.dp),
    )
}

@Composable
private fun RateLimitLine(snapshot: Snapshot) {
    val rpmRemaining = snapshot.rateLimitRemainingRequests ?: snapshot.rateLimitRemaining
    val rpmLimit = snapshot.rateLimitLimitRequests ?: snapshot.rateLimitLimit
    if (rpmRemaining != null && rpmLimit != null && rpmLimit > 0) {
        val low = (rpmRemaining.toDouble() / rpmLimit.toDouble()) * 100.0 < 20.0
        val reset = snapshot.rateLimitReset
        val text = if (reset != null) {
            val resetText = Format.reset(Instant.ofEpochSecond(reset).toString())
            stringResource(R.string.status_rpm, rpmRemaining, rpmLimit, resetText)
        } else {
            stringResource(R.string.status_rpm_simple, rpmRemaining, rpmLimit)
        }
        Text(
            text = text,
            style = MaterialTheme.typography.bodySmall,
            color = if (low) MaterialTheme.colorScheme.error
                    else MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(top = 4.dp),
        )
    }

    val tpmRemaining = snapshot.rateLimitRemainingTokens
    val tpmLimit = snapshot.rateLimitLimitTokens
    if (tpmRemaining != null && tpmLimit != null && tpmLimit > 0) {
        val low = (tpmRemaining.toDouble() / tpmLimit.toDouble()) * 100.0 < 20.0
        Text(
            text = stringResource(R.string.status_tpm_simple, tpmRemaining, tpmLimit),
            style = MaterialTheme.typography.bodySmall,
            color = if (low) MaterialTheme.colorScheme.error
                    else MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(top = 4.dp),
        )
    }
}

@Composable
private fun ResetLine(snapshot: Snapshot) {
    val reset = snapshot.resetAt ?: return
    Text(
        text = Format.reset(reset),
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.padding(top = 4.dp),
    )
}
