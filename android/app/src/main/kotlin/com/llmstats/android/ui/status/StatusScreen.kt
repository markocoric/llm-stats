package com.llmstats.android.ui.status

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Card
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.llmstats.android.data.RenderState
import com.llmstats.android.data.SettingsStore
import com.llmstats.android.data.summaryOrNull
import com.llmstats.android.domain.AccountSummary
import com.llmstats.android.domain.Format
import com.llmstats.android.domain.ProviderCatalog
import com.llmstats.android.domain.Snapshot
import com.llmstats.android.domain.planLabel
import com.llmstats.android.domain.warningSubject

/**
 * Every account, grouped by provider, warnings first — the "opened" half of the
 * product, mirroring the macOS popover.
 *
 * Rows are built from real text (not a custom RemoteView) so TalkBack reads them
 * correctly and a 200% font scale does not clip.
 */
@Composable
fun StatusScreen(
    state: RenderState,
    settings: SettingsStore,
    focusAccountId: String?,
) {
    val summary = state.summaryOrNull

    Column {
        Banner(state)

        if (summary == null || summary.accounts.isEmpty()) {
            Text(
                text = "No accounts yet. Add them in the web dashboard — this app " +
                    "is a viewer by design.",
                style = MaterialTheme.typography.bodyMedium,
                modifier = Modifier.padding(vertical = 12.dp),
            )
            return@Column
        }

        val groups = summary.accounts
            .groupBy { it.provider }
            .let { grouped ->
                ProviderCatalog.sortedProviders(grouped.keys).mapNotNull { provider ->
                    grouped[provider]?.let { provider to it }
                }
            }

        LazyColumn(
            modifier = Modifier.fillMaxWidth(),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            for ((provider, accounts) in groups) {
                item(key = "header-$provider") {
                    Text(
                        text = ProviderCatalog.title(provider),
                        style = MaterialTheme.typography.titleMedium,
                        fontWeight = FontWeight.SemiBold,
                        modifier = Modifier.padding(top = 6.dp),
                    )
                }
                items(accounts.sortedBy { it.sortOrder }, key = { it.id }) { account ->
                    AccountCard(
                        account = account,
                        highlighted = account.id == focusAccountId,
                    )
                }
            }

            item(key = "footer") {
                Text(
                    text = "Totals " + summary.totalsByCurrency.entries
                        .sortedBy { it.key }
                        .joinToString(" · ") { Format.compactCurrency(it.value, it.key) }
                        .ifBlank { "—" } +
                        " · synced " + Format.relative(summary.generatedAt),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(top = 8.dp, bottom = 12.dp),
                )
            }
        }
    }
}

@Composable
private fun Banner(state: RenderState) {
    val message = when (state) {
        is RenderState.Reauth -> "Access token rejected. Update it in Settings."
        is RenderState.Unreachable ->
            "Server unreachable (${state.reason}). Showing the last known values."
        is RenderState.Invalid -> "Server response unusable: ${state.detail}"
        is RenderState.Stale -> "Values may be outdated: ${state.detail}"
        RenderState.NotConfigured -> "Point the app at your server first."
        else -> null
    } ?: return

    Card(
        modifier = Modifier
            .fillMaxWidth()
            .padding(bottom = 10.dp),
    ) {
        Text(
            text = message,
            style = MaterialTheme.typography.bodySmall,
            modifier = Modifier.padding(12.dp),
        )
    }
}

@Composable
private fun AccountCard(account: AccountSummary, highlighted: Boolean) {
    val snapshot = account.latest

    Card(modifier = Modifier.fillMaxWidth()) {
        Column(modifier = Modifier.padding(12.dp)) {
            Row(modifier = Modifier.fillMaxWidth()) {
                Spacer(
                    modifier = Modifier
                        .width(4.dp)
                        .height(20.dp)
                        .clip(RoundedCornerShape(2.dp))
                        .background(
                            MaterialTheme.colorScheme.primary.copy(
                                alpha = if (account.isWarning) 1f else 0.5f,
                            ),
                        ),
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
                    text = "No data yet",
                    style = MaterialTheme.typography.bodySmall,
                    modifier = Modifier.padding(top = 8.dp),
                )
                return@Column
            }

            if (!snapshot.isOK) {
                Text(
                    // The server already truncates and redacts this text; it is
                    // rendered as plain text, never as markup.
                    text = snapshot.errorMessage ?: "Provider error",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.error,
                    modifier = Modifier.padding(top = 8.dp),
                )
                return@Column
            }

            PrimaryLine(snapshot)
            WindowLines(snapshot)
            SecondaryLine(snapshot)
            ResetLine(snapshot)
            if (account.isWarning) {
                Text(
                    text = "⚠ " + (account.warningSubject ?: "below the warning threshold"),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.error,
                    modifier = Modifier.padding(top = 6.dp),
                )
            }
        }
    }
}

@Composable
private fun PrimaryLine(snapshot: Snapshot) {
    val primary = snapshot.remaining?.let { Format.value(it, snapshot.unit) } ?: "—"
    val description = "${snapshot.unit} remaining $primary"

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
    ProgressBar(snapshot)
}

@Composable
private fun ProgressBar(snapshot: Snapshot) {
    val total = snapshot.limitTotal?.takeIf { it.isFinite() && it > 0 } ?: return
    val remaining = snapshot.remaining?.takeIf { it.isFinite() } ?: return
    val fraction = (remaining / total).toFloat().coerceIn(0f, 1f)

    Spacer(
        modifier = Modifier
            .fillMaxWidth()
            .height(6.dp)
            .padding(top = 6.dp)
            .clip(RoundedCornerShape(3.dp))
            .background(MaterialTheme.colorScheme.surfaceVariant),
    )
    Spacer(
        modifier = Modifier
            .fillMaxWidth(fraction)
            .height(6.dp)
            .clip(RoundedCornerShape(3.dp))
            .background(
                if (fraction < 0.2f) MaterialTheme.colorScheme.error
                else MaterialTheme.colorScheme.primary,
            ),
    )
}

@Composable
private fun WindowLines(snapshot: Snapshot) {
    if (snapshot.windows.isEmpty()) return
    Column(modifier = Modifier.padding(top = 6.dp)) {
        for (window in snapshot.windows) {
            val value = window.remaining?.let { Format.value(it, window.unit) } ?: "—"
            val reset = window.resetAt?.let { Format.reset(it) }?.takeIf { it != "reset unknown" }
            Text(
                text = buildString {
                    append(window.label)
                    append(": ")
                    append(value)
                    if (reset != null) {
                        append("  ·  ")
                        append(reset)
                    }
                },
                style = MaterialTheme.typography.bodySmall,
            )
        }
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
private fun ResetLine(snapshot: Snapshot) {
    val reset = snapshot.resetAt ?: return
    Text(
        text = Format.reset(reset),
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.padding(top = 4.dp),
    )
}
