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

    /**
     * Legacy recurring summary. Scheduled summaries are not supported; the
     * entry stays so previously persisted rules still decode instead of
     * resetting the whole settings file.
     */
    @Deprecated("Recurring summaries are not supported and never trigger.")
    DAILY_SUMMARY,

    /** Legacy weekly summary; see [DAILY_SUMMARY]. */
    @Deprecated("Recurring summaries are not supported and never trigger.")
    WEEKLY_SUMMARY,

    /**
     * Provider spend reached its [BudgetConfig.amount]. Evaluated by
     * [com.llmstats.android.notify.BudgetChecker], not the quota rule path.
     */
    BUDGET_EXCEEDED,
}
