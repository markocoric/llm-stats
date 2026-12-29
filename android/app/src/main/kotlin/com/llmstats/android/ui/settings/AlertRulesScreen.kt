package com.llmstats.android.ui.settings

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.llmstats.android.data.SettingsStore
import com.llmstats.android.data.SummaryRepository
import com.llmstats.android.data.summaryOrNull
import com.llmstats.android.domain.AlertRule
import com.llmstats.android.domain.AlertType
import com.llmstats.android.domain.Format
import java.util.Locale

/** Percent thresholds offered per account, matching the Smart Alerts presets. */
private val PERCENT_PRESETS = listOf(25.0, 10.0, 5.0)

/**
 * Per-account smart alert configuration.
 *
 * Each preset is a distinct [AlertRule] id so an account can alert at 25%, 10%
 * and 5% independently. Toggling a rule preserves its `lastTriggeredAt` instead
 * of deleting it, so re-enabling a quiet rule does not immediately re-alert.
 */
@Composable
fun AlertRulesScreen(
    modifier: Modifier = Modifier,
    repository: SummaryRepository,
    settings: SettingsStore,
) {
    val state by repository.state.collectAsState()
    val current by settings.state.collectAsState()
    val summary = state.summaryOrNull

    val accounts = summary?.accounts.orEmpty()
    val knownIds = accounts.map { it.id }.toSet()
    val orphanIds = current.alertRules
        .map { it.accountId }
        .filterNot { it in knownIds }
        .distinct()
    val entries = accounts.map { it.id to it.label } +
        orphanIds.map { id -> id to id }

    LazyColumn(
        modifier = modifier.fillMaxSize(),
        contentPadding = PaddingValues(vertical = 8.dp),
    ) {
        item {
            Text(
                text = "Choose when each account should notify you. Alerts fire after " +
                    "a successful sync and repeat at most once a day (summaries: daily " +
                    "or weekly).",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
            )
        }

        if (entries.isEmpty()) {
            item {
                Text(
                    text = "No accounts loaded yet. Sync once to configure alerts.",
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                )
            }
        }

        for ((accountId, label) in entries) {
            item(key = accountId) {
                AccountAlertSection(
                    accountId = accountId,
                    label = label.ifBlank { accountId },
                    settings = settings,
                )
            }
        }
    }
}

@Composable
private fun AccountAlertSection(
    accountId: String,
    label: String,
    settings: SettingsStore,
) {
    val current by settings.state.collectAsState()
    var expanded by remember(accountId) { mutableStateOf(false) }
    // Budget alerts are managed from the Budgets screen, so they are not counted
    // among the alert presets shown here.
    val ruleCount = current.alertRules.count {
        it.accountId == accountId && it.enabled && it.type != AlertType.BUDGET_EXCEEDED
    }

    ListItem(
        modifier = Modifier
            .fillMaxWidth()
            .clickable { expanded = !expanded },
        headlineContent = {
            Text(text = label, color = MaterialTheme.colorScheme.onSurface)
        },
        supportingContent = {
            val summary = if (ruleCount == 0) "No alerts" else "$ruleCount active"
            Text(text = summary, color = MaterialTheme.colorScheme.onSurfaceVariant)
        },
        trailingContent = {
            Text(
                text = if (expanded) "Hide" else "Show",
                color = MaterialTheme.colorScheme.primary,
            )
        },
    )

    if (!expanded) return

    Column(modifier = Modifier.padding(bottom = 8.dp)) {
        for (threshold in PERCENT_PRESETS) {
            AlertRuleRow(
                title = "Below ${Format.percent(threshold)}",
                subtitle = "Notify when remaining quota is ${Format.percent(threshold)} or less.",
                checked = isRuleEnabled(current.alertRules, accountId, AlertType.PERCENT_THRESHOLD, threshold),
                onChange = { enabled ->
                    setRuleEnabled(
                        settings,
                        accountId,
                        AlertType.PERCENT_THRESHOLD,
                        threshold,
                        enabled,
                    )
                },
            )
        }
        AlertRuleRow(
            title = "Quota exhausted",
            subtitle = "Notify when no quota remains.",
            checked = isRuleEnabled(current.alertRules, accountId, AlertType.QUOTA_EXHAUSTED, 0.0),
            onChange = { enabled ->
                setRuleEnabled(settings, accountId, AlertType.QUOTA_EXHAUSTED, 0.0, enabled)
            },
        )
        AlertRuleRow(
            title = "Daily summary",
            subtitle = "One summary notification every 24 hours.",
            checked = isRuleEnabled(current.alertRules, accountId, AlertType.DAILY_SUMMARY, 0.0),
            onChange = { enabled ->
                setRuleEnabled(settings, accountId, AlertType.DAILY_SUMMARY, 0.0, enabled)
            },
        )
        AlertRuleRow(
            title = "Weekly summary",
            subtitle = "One summary notification every 7 days.",
            checked = isRuleEnabled(current.alertRules, accountId, AlertType.WEEKLY_SUMMARY, 0.0),
            onChange = { enabled ->
                setRuleEnabled(settings, accountId, AlertType.WEEKLY_SUMMARY, 0.0, enabled)
            },
        )
    }
}

@Composable
private fun AlertRuleRow(
    title: String,
    subtitle: String,
    checked: Boolean,
    onChange: (Boolean) -> Unit,
) {
    ListItem(
        modifier = Modifier
            .fillMaxWidth()
            .clickable { onChange(!checked) }
            .padding(start = 16.dp),
        headlineContent = {
            Text(text = title, color = MaterialTheme.colorScheme.onSurface)
        },
        supportingContent = {
            Text(text = subtitle, color = MaterialTheme.colorScheme.onSurfaceVariant)
        },
        trailingContent = {
            Switch(checked = checked, onCheckedChange = onChange)
        },
    )
}

internal fun alertRuleId(accountId: String, type: AlertType, threshold: Double): String =
    when (type) {
        AlertType.PERCENT_THRESHOLD -> "$accountId:percent:${threshold.toInt()}"
        AlertType.BUDGET_EXCEEDED -> "$accountId:budget:${threshold.toInt()}"
        else -> "$accountId:${type.name.lowercase(Locale.ROOT)}"
    }

internal fun isRuleEnabled(
    rules: List<AlertRule>,
    accountId: String,
    type: AlertType,
    threshold: Double,
): Boolean {
    val id = alertRuleId(accountId, type, threshold)
    return rules.firstOrNull { it.id == id }?.enabled == true
}

internal fun setRuleEnabled(
    settings: SettingsStore,
    accountId: String,
    type: AlertType,
    threshold: Double,
    enabled: Boolean,
) {
    val id = alertRuleId(accountId, type, threshold)
    val existing = settings.current.alertRules.firstOrNull { it.id == id }
    when {
        existing != null -> settings.updateAlertRule(existing.copy(enabled = enabled))
        enabled -> settings.addAlertRule(
            AlertRule(
                id = id,
                accountId = accountId,
                type = type,
                threshold = threshold,
                enabled = true,
            ),
        )
    }
}
