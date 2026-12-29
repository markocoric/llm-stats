package com.llmstats.android.domain

import kotlinx.serialization.Serializable

/**
 * A client-side notification rule for one account.
 *
 * Rules are persisted in [com.llmstats.android.data.SettingsStore] and evaluated
 * after every fresh sync. Keeping them on the device means thresholds can be
 * changed without a server round-trip and without extending the server contract.
 */
@Serializable
data class AlertRule(
    val id: String,
    val accountId: String,
    val type: AlertType,
    val threshold: Double,
    val enabled: Boolean = true,
    val lastTriggeredAt: Long? = null,
)

@Serializable
enum class AlertType {
    /** Remaining quota fell to [AlertRule.threshold] percent or less. */
    PERCENT_THRESHOLD,

    /** Remaining quota reached zero. */
    QUOTA_EXHAUSTED,

    /** Recurring summary at most once per 24 hours. */
    DAILY_SUMMARY,

    /** Recurring summary at most once per 7 days. */
    WEEKLY_SUMMARY,

    /**
     * Provider spend reached its [BudgetConfig.amount]. Evaluated by
     * [com.llmstats.android.notify.BudgetChecker], not the quota rule path.
     */
    BUDGET_EXCEEDED,
}
