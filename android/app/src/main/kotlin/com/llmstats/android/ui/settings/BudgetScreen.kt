package com.llmstats.android.ui.settings

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.llmstats.android.R
import com.llmstats.android.data.SettingsStore
import com.llmstats.android.data.SummaryRepository
import com.llmstats.android.data.summaryOrNull
import com.llmstats.android.domain.BudgetConfig
import com.llmstats.android.domain.Format
import com.llmstats.android.domain.ProviderCatalog
import com.llmstats.android.domain.Summary
import com.llmstats.android.notify.BudgetChecker
import java.util.Locale
import java.util.UUID
import kotlinx.coroutines.launch

private const val DEFAULT_AMOUNT_TEXT = "50"

/**
 * Per-provider monthly budget configuration.
 *
 * Enabling a budget and tapping Save stores a [BudgetConfig] for the provider's
 * accounts. Current spend is derived from the latest snapshots by
 * [BudgetChecker] and renders "N/A" for providers without a `limit_total`
 * (PAYG), where monthly spend cannot be determined reliably.
 */
@Composable
fun BudgetScreen(
    modifier: Modifier = Modifier,
    repository: SummaryRepository,
    settings: SettingsStore,
) {
    val state by repository.state.collectAsState()
    val current by settings.state.collectAsState()
    val summary = state.summaryOrNull
    val providers = summary?.accounts.orEmpty().map { it.provider }.distinct()
    val orphanBudgets = current.budgets.filter { budget ->
        providers.none { it == budget.provider }
    }

    // Pull the server-side budgets when the screen opens; local budgets are
    // uploaded on the first run so older installs migrate transparently.
    LaunchedEffect(repository) {
        repository.syncBudgets()
    }

    LazyColumn(
        modifier = modifier.fillMaxSize(),
        contentPadding = PaddingValues(vertical = 8.dp),
    ) {
        item {
            Text(
                text = stringResource(R.string.budget_description),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
            )
        }

        if (providers.isEmpty() && current.budgets.isEmpty()) {
            item {
                Text(
                    text = stringResource(R.string.budget_no_accounts),
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                )
            }
        }

        for (provider in providers) {
            val budget = current.budgets.firstOrNull { it.provider == provider }
            item(key = "provider:$provider") {
                ProviderBudgetCard(
                    provider = provider,
                    summary = summary,
                    budget = budget,
                    settings = settings,
                    repository = repository,
                )
            }
        }

        for (budget in orphanBudgets) {
            item(key = "orphan:${budget.id}") {
                OrphanBudgetRow(
                    budget = budget,
                    settings = settings,
                    repository = repository,
                )
            }
        }
    }
}

@Composable
private fun ProviderBudgetCard(
    provider: String,
    summary: Summary?,
    budget: BudgetConfig?,
    settings: SettingsStore,
    repository: SummaryRepository,
) {
    val scope = rememberCoroutineScope()
    val currency = budget?.currency ?: "USD"
    val currentSpend = summary?.let { BudgetChecker.spentForProvider(it, provider) }
    var enabled by remember(provider, budget?.id) { mutableStateOf(budget != null) }
    var amountText by remember(provider, budget?.id) {
        mutableStateOf(formatAmount(budget?.amount ?: 50.0))
    }
    val amount = parseBudgetAmount(amountText)

    Card(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp, vertical = 8.dp),
        shape = RoundedCornerShape(12.dp),
        colors = CardDefaults.cardColors(
            containerColor = MaterialTheme.colorScheme.surfaceVariant,
        ),
    ) {
        Column(modifier = Modifier.padding(16.dp)) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = ProviderCatalog.title(provider),
                        style = MaterialTheme.typography.titleMedium,
                        color = MaterialTheme.colorScheme.onSurface,
                    )
                    Text(
                        text = currentSpendText(currentSpend, currency),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                Switch(
                    checked = enabled,
                    onCheckedChange = { on ->
                        enabled = on
                        if (!on && budget != null) {
                            settings.removeBudget(budget.id)
                            scope.launch { repository.deleteBudget(budget.id) }
                        }
                    },
                )
            }

            if (enabled) {
                Spacer(modifier = Modifier.padding(top = 8.dp))
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    OutlinedTextField(
                        value = amountText,
                        onValueChange = { amountText = it },
                        label = { Text(stringResource(R.string.budget_monthly_budget, currency)) },
                        singleLine = true,
                        isError = amount == null,
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                        modifier = Modifier.weight(1f),
                    )
                    Spacer(modifier = Modifier.width(8.dp))
                    Button(
                        enabled = amount != null,
                        onClick = {
                            val value = amount ?: return@Button
                            val updated = if (budget == null) {
                                BudgetConfig(
                                    id = UUID.randomUUID().toString(),
                                    provider = provider,
                                    amount = value,
                                    currency = currency,
                                ).also(settings::addBudget)
                            } else {
                                budget.copy(amount = value).also(settings::updateBudget)
                            }
                            scope.launch { repository.saveBudget(updated) }
                        },
                    ) {
                        Text(stringResource(R.string.save))
                    }
                }
            }
        }
    }
}

@Composable
private fun OrphanBudgetRow(
    budget: BudgetConfig,
    settings: SettingsStore,
    repository: SummaryRepository,
) {
    val scope = rememberCoroutineScope()
    Card(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp, vertical = 8.dp),
        shape = RoundedCornerShape(12.dp),
        colors = CardDefaults.cardColors(
            containerColor = MaterialTheme.colorScheme.surfaceVariant,
        ),
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(16.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    text = ProviderCatalog.title(budget.provider),
                    style = MaterialTheme.typography.titleMedium,
                    color = MaterialTheme.colorScheme.onSurface,
                )
                Text(
                    text = Format.value(budget.amount, budget.currency) + " · " +
                        stringResource(R.string.budget_provider_not_in_summary),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            TextButton(onClick = {
                settings.removeBudget(budget.id)
                scope.launch { repository.deleteBudget(budget.id) }
            }) {
                Text(stringResource(R.string.budget_remove))
            }
        }
    }
}

@Composable
private fun currentSpendText(spent: Double?, currency: String): String =
    if (spent == null) {
        stringResource(R.string.budget_current_spend_none)
    } else {
        stringResource(R.string.budget_current_spend, Format.value(spent, currency))
    }

internal fun parseBudgetAmount(text: String): Double? {
    val parsed = text.trim().replace(',', '.').toDoubleOrNull() ?: return null
    return parsed.takeIf { it.isFinite() && it > 0.0 }
}

private fun formatAmount(value: Double): String {
    if (!value.isFinite() || value <= 0.0) return DEFAULT_AMOUNT_TEXT
    val whole = value.toLong()
    return if (value == whole.toDouble()) {
        whole.toString()
    } else {
        String.format(Locale.ROOT, "%.2f", value).trimEnd('0').trimEnd('.')
    }
}
