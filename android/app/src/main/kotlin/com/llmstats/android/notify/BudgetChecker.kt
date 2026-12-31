package com.llmstats.android.notify

import android.content.Context
import com.llmstats.android.container
import com.llmstats.android.domain.BudgetAlert
import com.llmstats.android.domain.BudgetConfig
import com.llmstats.android.domain.Summary
import java.time.LocalDate
import java.time.ZoneId
import java.util.Locale

/**
 * Evaluates user-defined per-provider budgets against the latest snapshots.
 *
 * The server is authoritative: when a summary carries `budget_alerts`, those are
 * returned as-is. Older servers omit the field, so the client falls back to its
 * local limit-based calculation (`limit_total - remaining`); prepaid providers
 * have no reliable monthly baseline and render as "N/A" in the UI.
 */
object BudgetChecker {

    /**
     * Total spend for [provider] across all enabled accounts that have a
     * `limit_total`. Returns `null` when no account supplies a usable reading,
     * which the UI renders as "N/A" instead of pretending zero spend.
     */
    fun spentForProvider(summary: Summary, provider: String): Double? {
        var total = 0.0
        var hasData = false
        for (account in summary.accounts) {
            if (account.provider != provider || !account.enabled) continue
            val snapshot = account.latest ?: continue
            if (!snapshot.isOK) continue
            val limitTotal = snapshot.limitTotal ?: continue
            val remaining = snapshot.remaining ?: continue
            if (!limitTotal.isFinite() || !remaining.isFinite()) continue
            total += (limitTotal - remaining).coerceAtLeast(0.0)
            hasData = true
        }
        return if (hasData) total else null
    }

    /**
     * Prefers the server's `budget_alerts` when present; older servers omit the
     * field and fall back to local evaluation.
     */
    fun checkBudgets(
        summary: Summary,
        budgets: List<BudgetConfig> = emptyList(),
    ): List<BudgetAlert> {
        if (summary.budgetAlerts.isNotEmpty()) {
            return summary.budgetAlerts
        }
        return evaluateLocalBudgets(summary, budgets)
    }

    /** Local backward-compatible evaluation used when the server has no alerts. */
    fun evaluateLocalBudgets(
        summary: Summary,
        budgets: List<BudgetConfig> = emptyList(),
    ): List<BudgetAlert> {
        val alerts = mutableListOf<BudgetAlert>()
        for (budget in budgets) {
            if (!budget.amount.isFinite() || budget.amount <= 0.0) continue
            val spent = spentForProvider(summary, budget.provider) ?: continue
            if (spent >= budget.amount) {
                alerts.add(
                    BudgetAlert(
                        budgetId = budget.id,
                        provider = budget.provider,
                        amount = budget.amount,
                        spent = spent,
                        currency = budget.currency,
                        message = String.format(
                            Locale.ROOT,
                            "%s budget exceeded: %.2f / %.2f %s",
                            budget.provider,
                            spent,
                            budget.amount,
                            budget.currency,
                        ),
                    ),
                )
            }
        }
        return alerts
    }

    /**
     * Posts one notification per exceeded budget, throttled to once per provider
     * per day so a 15-minute poll cannot buzz repeatedly while spend sits over
     * the limit. Returns the alerts that were detected, not only those posted.
     */
    fun notifyExceeded(context: Context, summary: Summary, budgets: List<BudgetConfig>): List<BudgetAlert> {
        val alerts = checkBudgets(summary, budgets)
        if (alerts.isEmpty() || !Channels.canPost(context)) return alerts

        val store = context.container.alertLog
        val today = LocalDate.now(ZoneId.systemDefault()).toString()
        for (alert in alerts) {
            val key = "budget:${alert.provider}"
            if (store.alertedOn(key, today)) continue
            val account = summary.accounts.firstOrNull {
                it.provider == alert.provider && it.enabled
            } ?: summary.accounts.firstOrNull { it.provider == alert.provider }
            AlertNotifier.postBudgetAlert(context, account, alert)
            store.markAlerted(key, today)
        }
        return alerts
    }
}
