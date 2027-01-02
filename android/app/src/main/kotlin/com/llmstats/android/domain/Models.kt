package com.llmstats.android.domain

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement

/**
 * Mirrors the server contract of `GET /api/v1/summary`.
 *
 * Every optional field is defaulted rather than nullable-with-assertion, because
 * an older or newer server must degrade to a missing value instead of a crash.
 * `windows` in particular is absent from server versions before multi-window
 * support, so it defaults to an empty list.
 */
@Serializable
data class Summary(
    @SerialName("generated_at") val generatedAt: String = "",
    @SerialName("totals_by_currency") val totalsByCurrency: Map<String, Double> = emptyMap(),
    @SerialName("has_warnings") val hasWarnings: Boolean = false,
    val accounts: List<AccountSummary> = emptyList(),
    /** Sum of 24h monetary spend across providers; null when none report USD. */
    @SerialName("total_usage_24h_usd") val totalUsage24hUsd: Double? = null,
    /** Per-provider 24h spend, server-sorted highest first. */
    @SerialName("provider_usage_24h") val providerUsage24h: List<ProviderUsage> = emptyList(),
    /** Server-computed badge for the requested mode; null means nothing to show. */
    @SerialName("badge_text") val badgeText: String? = null,
    /** Alerts currently active on the server. */
    @SerialName("active_alerts") val activeAlerts: List<ActiveAlert> = emptyList(),
    /** Budgets exceeded according to the server. */
    @SerialName("budget_alerts") val budgetAlerts: List<BudgetAlert> = emptyList(),
)

/** Mirrors `GET /api/v1/analytics`. */
@Serializable
data class AnalyticsResponse(
    val range: String = "",
    @SerialName("total_spend_usd") val totalSpendUsd: Double = 0.0,
    @SerialName("total_tokens") val totalTokens: Long = 0,
    @SerialName("total_input_tokens") val totalInputTokens: Long = 0,
    @SerialName("total_output_tokens") val totalOutputTokens: Long = 0,
    /** True when token totals include values estimated from USD spend. */
    @SerialName("is_estimated") val isEstimated: Boolean = false,
    @SerialName("tokens_per_dollar") val tokensPerDollar: Double = 0.0,
    @SerialName("daily_data") val dailyData: List<DailyDataPoint> = emptyList(),
    @SerialName("provider_breakdown") val providerBreakdown: List<ProviderBreakdown> = emptyList(),
    /** Per-provider usage with per-quota breakdown (newer servers). */
    @SerialName("provider_usage") val providerUsage: List<ProviderUsage> = emptyList(),
    /** Spend per account tag, populated when the server groups by tag. */
    @SerialName("tag_breakdown") val tagBreakdown: List<TagBreakdown> = emptyList(),
)

/** Usage for one independently tracked quota type. */
@Serializable
data class QuotaUsage(
    @SerialName("quota_type") val quotaType: String = "",
    @SerialName("quota_label") val quotaLabel: String = "",
    @SerialName("usage_usd") val usageUsd: Double = 0.0,
    @SerialName("usage_tokens") val usageTokens: Long = 0,
    @SerialName("is_estimated") val isEstimated: Boolean = false,
)

/** One account tag's share of spend. */
@Serializable
data class TagBreakdown(
    val tag: String = "",
    @SerialName("spend_usd") val spendUsd: Double = 0.0,
    val percentage: Double = 0.0,
)

/** One day of aggregated spend across every provider. */
@Serializable
data class DailyDataPoint(
    val date: String = "",
    @SerialName("spend_usd") val spendUsd: Double = 0.0,
    val tokens: Long = 0,
    @SerialName("input_tokens") val inputTokens: Long = 0,
    @SerialName("output_tokens") val outputTokens: Long = 0,
    @SerialName("is_estimated") val isEstimated: Boolean = false,
)

/** One provider's share of spend in the selected analytics range. */
@Serializable
data class ProviderBreakdown(
    val provider: String = "",
    @SerialName("spend_usd") val spendUsd: Double = 0.0,
    val percentage: Double = 0.0,
    /** Per-quota usage for providers with multiple independent quotas. */
    val quotas: List<QuotaUsage> = emptyList(),
)

/** Mirrors `GET /api/v1/cost-intelligence`. */
@Serializable
data class CostIntelligenceResponse(
    val period: String = "30d",
    @SerialName("total_spend") val totalSpend: Double = 0.0,
    @SerialName("total_tokens") val totalTokens: Long = 0,
    val providers: List<ProviderCostComparison> = emptyList(),
)

/** One provider's effective cost per 1M tokens compared with market pricing. */
@Serializable
data class ProviderCostComparison(
    val name: String = "",
    @SerialName("your_cost_per_m") val yourCostPerM: Double = 0.0,
    @SerialName("market_avg_per_m") val marketAvgPerM: Double = 0.0,
    @SerialName("diff_percentage") val diffPercentage: Double = 0.0,
    val status: String = "good",
    val recommendation: String? = null,
)

/** Mirrors `GET /api/v1/plan-recommendation`. */
@Serializable
data class PlanRecommendationResponse(
    @SerialName("period_days") val periodDays: Int = 90,
    val recommendations: List<PlanRecommendation> = emptyList(),
)

/** One provider's subscription-vs-PAYG recommendation. */
@Serializable
data class PlanRecommendation(
    val provider: String = "",
    @SerialName("current_avg_monthly_spend") val currentAvgMonthlySpend: Double = 0.0,
    @SerialName("plan_name") val planName: String = "",
    @SerialName("plan_cost") val planCost: Double = 0.0,
    @SerialName("potential_savings") val potentialSavings: Double = 0.0,
    val action: String = "stay_payg",
    val message: String = "",
)

/** One recorded reference price point from `GET /api/v1/pricing-history`. */
@Serializable
data class PricingHistoryPoint(
    val date: String = "",
    @SerialName("input_price") val inputPrice: Double = 0.0,
    @SerialName("output_price") val outputPrice: Double = 0.0,
)

/** One provider's contribution to the 24h spend overview or analytics range. */
@Serializable
data class ProviderUsage(
    val provider: String = "",
    /** 24h spend field from `summary.provider_usage_24h`. */
    @SerialName("usage_usd") val usageUsd: Double = 0.0,
    /** Analytics-range totals; defaulted for older payloads and summary rows. */
    @SerialName("total_usage_usd") val totalUsageUsd: Double = 0.0,
    @SerialName("total_usage_tokens") val totalUsageTokens: Long = 0,
    val tokens: TokenData = TokenData(),
    val quotas: List<QuotaUsage> = emptyList(),
)

/** Token count paired with an estimation flag. */
@Serializable
data class TokenData(
    val count: Long = 0,
    @SerialName("is_estimated") val isEstimated: Boolean = false,
)

/** A server-evaluated budget whose spend has reached the configured amount. */
@Serializable
data class BudgetAlert(
    @SerialName("budget_id") val budgetId: String = "",
    val provider: String = "",
    val amount: Double = 0.0,
    val spent: Double = 0.0,
    val currency: String = "USD",
    val message: String = "",
) {
    /** Alias kept for callers that read the local budget terminology. */
    val budget: Double get() = amount
}

/** A server-evaluated alert rule that is currently firing. */
@Serializable
data class ActiveAlert(
    @SerialName("rule_id") val ruleId: String = "",
    @SerialName("account_id") val accountId: String = "",
    @SerialName("rule_type") val ruleType: String = "",
    val threshold: Double = 0.0,
    @SerialName("current_value") val currentValue: Double = 0.0,
    val message: String = "",
)

@Serializable
data class AccountSummary(
    val id: String = "",
    val label: String = "",
    val provider: String = "",
    val enabled: Boolean = true,
    @SerialName("sort_order") val sortOrder: Int = 0,
    @SerialName("warn_threshold") val warnThreshold: Double? = null,
    /** Account tag, e.g. Personal or Work. */
    val tag: String = "Personal",
    @SerialName("is_warning") val isWarning: Boolean = false,
    val latest: Snapshot? = null,
)

@Serializable
data class Snapshot(
    @SerialName("fetched_at") val fetchedAt: String = "",
    val status: String = "",
    @SerialName("error_message") val errorMessage: String? = null,
    val unit: String = "",
    val remaining: Double? = null,
    @SerialName("limit_total") val limitTotal: Double? = null,
    val used: Double? = null,
    @SerialName("secondary_balance") val secondaryBalance: Double? = null,
    @SerialName("secondary_label") val secondaryLabel: String? = null,
    @SerialName("reset_at") val resetAt: String? = null,
    @SerialName("usage_24h_usd") val usage24hUsd: Double? = null,
    @SerialName("usage_24h_tokens") val usage24hTokens: Long? = null,
    @SerialName("rate_limit_remaining") val rateLimitRemaining: Long? = null,
    @SerialName("rate_limit_limit") val rateLimitLimit: Long? = null,
    @SerialName("rate_limit_reset") val rateLimitReset: Long? = null,
    @SerialName("rate_limit_remaining_requests") val rateLimitRemainingRequests: Long? = null,
    @SerialName("rate_limit_limit_requests") val rateLimitLimitRequests: Long? = null,
    @SerialName("rate_limit_remaining_tokens") val rateLimitRemainingTokens: Long? = null,
    @SerialName("rate_limit_limit_tokens") val rateLimitLimitTokens: Long? = null,
    val windows: List<QuotaWindow> = emptyList(),
    @SerialName("model_usage") val modelUsage: List<ModelUsage> = emptyList(),
    /** Server-sorted, percentage-annotated breakdown. */
    @SerialName("model_breakdown") val modelBreakdown: List<ModelBreakdownItem> = emptyList(),
    @SerialName("raw_json") val rawJson: JsonElement? = null,
) {
    val isOK: Boolean get() = status == "ok"
}

/**
 * Consumption for one model or tool within a provider.
 *
 * The unit is whatever the server reports for that breakdown (`PERCENT`,
 * `TOKENS`, `CREDITS`), so the UI never guesses whether a number is money or
 * tokens.
 */
@Serializable
data class ModelUsage(
    @SerialName("model_name") val modelName: String = "",
    val usage: Double = 0.0,
    val unit: String = "",
)

/** One row of the server-computed model breakdown. */
@Serializable
data class ModelBreakdownItem(
    @SerialName("model_name") val modelName: String = "",
    val usage: Double = 0.0,
    val unit: String = "",
    @SerialName("share_percentage") val sharePercentage: Double = 0.0,
)

@Serializable
data class QuotaWindow(
    val label: String = "",
    val unit: String = "",
    val remaining: Double? = null,
    @SerialName("limit_total") val limitTotal: Double? = null,
    val used: Double? = null,
    @SerialName("reset_at") val resetAt: String? = null,
)

/** Stable identity for notifications and Compose lists. */
val QuotaWindow.key: String get() = "$label|${resetAt.orEmpty()}"

/**
 * Mirrors `GET /api/v1/accounts/{id}/history`.
 *
 * Each point is a `HistoryPoint` on the server, which is a strict subset of the
 * [Snapshot] fields — the same model used by `latest` in the summary. Reusing it
 * keeps one decoder for both: the fields a history point omits
 * (`secondary_balance`, `secondary_label`, `reset_at`) simply stay at their
 * defaults, and unknown future fields are ignored by the client's `Json`.
 */
@Serializable
data class HistoryResponse(
    @SerialName("account_id") val accountId: String = "",
    val range: String = "",
    val points: List<Snapshot> = emptyList(),
    /** Server-computed usage stats (total used, burn rate, days left). */
    @SerialName("usage_analytics") val usageAnalytics: UsageAnalytics? = null,
)

/** Server-computed usage statistics over a history range. */
@Serializable
data class UsageAnalytics(
    @SerialName("total_used") val totalUsed: Double = 0.0,
    @SerialName("avg_daily_usage") val avgDailyUsage: Double = 0.0,
    @SerialName("days_until_exhaustion") val daysUntilExhaustion: Double? = null,
    val unit: String = "",
)

/**
 * Distinguishes plan shapes the way the macOS popover does, so a prepaid balance
 * and a percentage window are never described with the same words.
 */
val AccountSummary.planLabel: String?
    get() {
        val snapshot = latest ?: return null
        if (!snapshot.isOK) return null
        return when (snapshot.unit.uppercase()) {
            "PERCENT" -> "Time limit"
            "USD", "CNY" ->
                if (snapshot.limitTotal == null) "Prepaid" else "Credit plan"
            else -> null
        }
    }

/**
 * Names the window that actually caused the warning, mirroring
 * `AccountSummary.warningSubject` in the macOS app: the primary metric can look
 * healthy while a weekly window is the binding limit.
 */
val AccountSummary.warningSubject: String?
    get() {
        val snapshot = latest ?: return null
        if (!isWarning || warnThreshold == null || !snapshot.isOK) return null

        val unit = snapshot.unit
        var lowestLabel: String? = null
        var lowestRemaining = snapshot.remaining

        for (window in snapshot.windows) {
            if (window.unit != unit) continue
            val remaining = window.remaining ?: continue
            val current = lowestRemaining
            if (current == null || remaining < current) {
                lowestRemaining = remaining
                lowestLabel = window.label
            }
        }

        return lowestLabel?.let { "$it is below the warning threshold" }
            ?: "Below the warning threshold"
    }

/** Mirrors `GET /api/v1/local-ollama`. */
@Serializable
data class LocalOllamaStatusResponse(
    @SerialName("generated_at") val generatedAt: String = "",
    val devices: List<DeviceOllamaStatus> = emptyList(),
)

/** Latest local Ollama report from one device. */
@Serializable
data class DeviceOllamaStatus(
    @SerialName("device_id") val deviceId: String = "",
    @SerialName("recorded_at") val recordedAt: Long = 0,
    val models: List<LocalOllamaModelView> = emptyList(),
)

/** One model reported by a local Ollama instance. */
@Serializable
data class LocalOllamaModelView(
    @SerialName("model_name") val modelName: String = "",
    @SerialName("size_bytes") val sizeBytes: Long? = null,
    @SerialName("vram_usage_bytes") val vramUsageBytes: Long? = null,
)

/** Request body of `POST /api/v1/local-ollama/report`. */
@Serializable
data class LocalOllamaReportRequest(
    @SerialName("device_id") val deviceId: String,
    val models: List<LocalOllamaModelView> = emptyList(),
    val status: String = "ok",
    @SerialName("recorded_at") val recordedAt: Long? = null,
)
