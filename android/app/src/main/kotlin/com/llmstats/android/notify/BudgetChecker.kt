package com.llmstats.android.notify

import android.content.Context
import com.llmstats.android.container
import com.llmstats.android.domain.BudgetAlert
import com.llmstats.android.domain.Summary
import java.time.LocalDate
import java.time.ZoneId

/**
 * Displays budgets exceeded according to the server.
 *
 * The server is authoritative: `summary.budget_alerts` is returned as-is.
 * `spentForProvider` remains for the budget screen's live spend preview.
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

    /** Returns the server-evaluated budget alerts for the summary. */
    fun checkBudgets(summary: Summary): List<BudgetAlert> = summary.budgetAlerts

    /**
     * Posts one notification per exceeded budget, throttled to once per provider
     * per day so a 15-minute poll cannot buzz repeatedly while spend sits over
     * the limit. Returns the alerts that were detected, not only those posted.
     */
    fun notifyExceeded(context: Context, summary: Summary): List<BudgetAlert> {
        val alerts = checkBudgets(summary)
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
