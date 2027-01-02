import Foundation
import SwiftUI

// MARK: - Server version

/// Response of `GET /api/v1/version`.
struct ServerVersion: Codable, Equatable, Sendable {
    static let required = "1.3.0"

    let version: String
    let minClientVersion: String
    let features: [String]

    enum CodingKeys: String, CodingKey {
        case version
        case minClientVersion = "min_client_version"
        case features
    }

    /// True when this server version satisfies `minimum`.
    func isSupported(minimum: String = ServerVersion.required) -> Bool {
        Self.compareVersions(version, minimum) >= 0
    }

    /// Compares dotted numeric versions; missing components count as zero.
    static func compareVersions(_ left: String, _ right: String) -> Int {
        let leftParts = left.trimmingCharacters(in: .whitespaces)
            .split(separator: ".")
            .map { Int($0) ?? 0 }
        let rightParts = right.trimmingCharacters(in: .whitespaces)
            .split(separator: ".")
            .map { Int($0) ?? 0 }
        let count = max(leftParts.count, rightParts.count)
        for index in 0..<count {
            let a = index < leftParts.count ? leftParts[index] : 0
            let b = index < rightParts.count ? rightParts[index] : 0
            if a != b { return a < b ? -1 : 1 }
        }
        return 0
    }
}

// MARK: - API models (server contract /api/v1/summary)

/// A server-evaluated alert rule that is currently firing.
struct ActiveAlert: Codable, Identifiable, Equatable, Sendable {
    let ruleID: String
    let accountID: String
    let ruleType: String
    let threshold: Double
    let currentValue: Double
    let message: String

    var id: String { ruleID }

    enum CodingKeys: String, CodingKey {
        case ruleID = "rule_id"
        case accountID = "account_id"
        case ruleType = "rule_type"
        case threshold
        case currentValue = "current_value"
        case message
    }
}

/// A server-evaluated budget whose spend has reached the configured amount.
struct BudgetAlert: Codable, Identifiable, Equatable, Sendable {
    let budgetID: String
    let provider: String
    let amount: Double
    let spent: Double
    let currency: String
    let message: String

    var id: String { budgetID }

    enum CodingKeys: String, CodingKey {
        case budgetID = "budget_id"
        case provider
        case amount
        case spent
        case currency
        case message
    }
}

struct Summary: Codable, Sendable {
    let generatedAt: String
    let totalsByCurrency: [String: Double]
    let hasWarnings: Bool
    let accounts: [AccountSummary]
    /// Server-rendered badge for the requested mode; nil means nothing to show.
    let badgeText: String?
    /// Alerts currently active on the server.
    let activeAlerts: [ActiveAlert]
    /// Budgets exceeded on the server.
    let budgetAlerts: [BudgetAlert]

    init(
        generatedAt: String,
        totalsByCurrency: [String: Double],
        hasWarnings: Bool,
        accounts: [AccountSummary],
        badgeText: String? = nil,
        activeAlerts: [ActiveAlert] = [],
        budgetAlerts: [BudgetAlert] = []
    ) {
        self.generatedAt = generatedAt
        self.totalsByCurrency = totalsByCurrency
        self.hasWarnings = hasWarnings
        self.accounts = accounts
        self.badgeText = badgeText
        self.activeAlerts = activeAlerts
        self.budgetAlerts = budgetAlerts
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        generatedAt = try container.decode(String.self, forKey: .generatedAt)
        totalsByCurrency = try container.decode([String: Double].self, forKey: .totalsByCurrency)
        hasWarnings = try container.decode(Bool.self, forKey: .hasWarnings)
        accounts = try container.decode([AccountSummary].self, forKey: .accounts)
        badgeText = try container.decodeIfPresent(String.self, forKey: .badgeText)
        activeAlerts = try container.decodeIfPresent([ActiveAlert].self, forKey: .activeAlerts) ?? []
        budgetAlerts = try container.decodeIfPresent([BudgetAlert].self, forKey: .budgetAlerts) ?? []
    }

    enum CodingKeys: String, CodingKey {
        case generatedAt = "generated_at"
        case totalsByCurrency = "totals_by_currency"
        case hasWarnings = "has_warnings"
        case accounts
        case badgeText = "badge_text"
        case activeAlerts = "active_alerts"
        case budgetAlerts = "budget_alerts"
    }
}

struct AccountSummary: Codable, Identifiable, Sendable {
    let id: String
    let label: String
    let provider: String
    let enabled: Bool
    let sortOrder: Int
    let warnThreshold: Double?
    let isWarning: Bool
    let latest: Snapshot?

    enum CodingKeys: String, CodingKey {
        case id
        case label
        case provider
        case enabled
        case sortOrder = "sort_order"
        case warnThreshold = "warn_threshold"
        case isWarning = "is_warning"
        case latest
    }
}

/// One row of the server-computed model breakdown.
struct ModelBreakdownItem: Codable, Equatable, Sendable {
    let modelName: String
    let usage: Double
    let unit: String
    let sharePercentage: Double

    enum CodingKeys: String, CodingKey {
        case modelName = "model_name"
        case usage
        case unit
        case sharePercentage = "share_percentage"
    }
}

struct Snapshot: Codable, Sendable {
    let fetchedAt: String
    let status: String
    let errorMessage: String?
    let unit: String
    let remaining: Double?
    let limitTotal: Double?
    let used: Double?
    let secondaryBalance: Double?
    let secondaryLabel: String?
    let resetAt: String?
    let usage24hUsd: Double?
    let usage24hTokens: Int?
    let windows: [QuotaWindow]
    /// Server-sorted, percentage-annotated breakdown.
    let modelBreakdown: [ModelBreakdownItem]

    init(
        fetchedAt: String,
        status: String,
        errorMessage: String?,
        unit: String,
        remaining: Double?,
        limitTotal: Double?,
        used: Double?,
        secondaryBalance: Double?,
        secondaryLabel: String?,
        resetAt: String?,
        usage24hUsd: Double?,
        usage24hTokens: Int?,
        windows: [QuotaWindow],
        modelBreakdown: [ModelBreakdownItem] = []
    ) {
        self.fetchedAt = fetchedAt
        self.status = status
        self.errorMessage = errorMessage
        self.unit = unit
        self.remaining = remaining
        self.limitTotal = limitTotal
        self.used = used
        self.secondaryBalance = secondaryBalance
        self.secondaryLabel = secondaryLabel
        self.resetAt = resetAt
        self.usage24hUsd = usage24hUsd
        self.usage24hTokens = usage24hTokens
        self.windows = windows
        self.modelBreakdown = modelBreakdown
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        fetchedAt = try container.decode(String.self, forKey: .fetchedAt)
        status = try container.decode(String.self, forKey: .status)
        errorMessage = try container.decodeIfPresent(String.self, forKey: .errorMessage)
        unit = try container.decode(String.self, forKey: .unit)
        remaining = try container.decodeIfPresent(Double.self, forKey: .remaining)
        limitTotal = try container.decodeIfPresent(Double.self, forKey: .limitTotal)
        used = try container.decodeIfPresent(Double.self, forKey: .used)
        secondaryBalance = try container.decodeIfPresent(Double.self, forKey: .secondaryBalance)
        secondaryLabel = try container.decodeIfPresent(String.self, forKey: .secondaryLabel)
        resetAt = try container.decodeIfPresent(String.self, forKey: .resetAt)
        usage24hUsd = try container.decodeIfPresent(Double.self, forKey: .usage24hUsd)
        usage24hTokens = try container.decodeIfPresent(Int.self, forKey: .usage24hTokens)
        windows = try container.decodeIfPresent([QuotaWindow].self, forKey: .windows) ?? []
        modelBreakdown = try container.decodeIfPresent([ModelBreakdownItem].self, forKey: .modelBreakdown) ?? []
    }

    enum CodingKeys: String, CodingKey {
        case fetchedAt = "fetched_at"
        case status
        case errorMessage = "error_message"
        case unit
        case remaining
        case limitTotal = "limit_total"
        case used
        case secondaryBalance = "secondary_balance"
        case secondaryLabel = "secondary_label"
        case resetAt = "reset_at"
        case usage24hUsd = "usage_24h_usd"
        case usage24hTokens = "usage_24h_tokens"
        case windows
        case modelBreakdown = "model_breakdown"
    }

    var isOK: Bool { status == "ok" }
}

struct QuotaWindow: Codable, Identifiable, Sendable {
    let label: String
    let unit: String
    let remaining: Double?
    let limitTotal: Double?
    let used: Double?
    let resetAt: String?

    enum CodingKeys: String, CodingKey {
        case label
        case unit
        case remaining
        case limitTotal = "limit_total"
        case used
        case resetAt = "reset_at"
    }

    var id: String { "\(label)|\(resetAt ?? "")" }
}

// MARK: - Analytics API models (per-quota)

/// Usage for one independently tracked quota type.
struct QuotaUsage: Codable, Identifiable, Equatable, Sendable {
    let quotaType: String
    let quotaLabel: String
    let usageUsd: Double
    let usageTokens: Int

    var id: String { quotaType }

    enum CodingKeys: String, CodingKey {
        case quotaType = "quota_type"
        case quotaLabel = "quota_label"
        case usageUsd = "usage_usd"
        case usageTokens = "usage_tokens"
    }
}

/// Usage for one provider, broken down by quota type.
struct ProviderUsage: Codable, Identifiable, Equatable, Sendable {
    let provider: String
    let totalUsageUsd: Double
    let totalUsageTokens: Int
    let quotas: [QuotaUsage]

    var id: String { provider }

    enum CodingKeys: String, CodingKey {
        case provider
        case totalUsageUsd = "total_usage_usd"
        case totalUsageTokens = "total_usage_tokens"
        case quotas
    }
}

/// One day of aggregated token and spend data from the analytics endpoint.
struct DailyDataPoint: Codable, Equatable, Sendable {
    let date: String
    let spendUsd: Double
    let tokens: Int
    let inputTokens: Int
    let outputTokens: Int
    let isEstimated: Bool

    init(
        date: String,
        spendUsd: Double,
        tokens: Int,
        inputTokens: Int = 0,
        outputTokens: Int = 0,
        isEstimated: Bool = false
    ) {
        self.date = date
        self.spendUsd = spendUsd
        self.tokens = tokens
        self.inputTokens = inputTokens
        self.outputTokens = outputTokens
        self.isEstimated = isEstimated
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        date = try container.decodeIfPresent(String.self, forKey: .date) ?? ""
        spendUsd = try container.decodeIfPresent(Double.self, forKey: .spendUsd) ?? 0
        tokens = try container.decodeIfPresent(Int.self, forKey: .tokens) ?? 0
        inputTokens = try container.decodeIfPresent(Int.self, forKey: .inputTokens) ?? 0
        outputTokens = try container.decodeIfPresent(Int.self, forKey: .outputTokens) ?? 0
        isEstimated = try container.decodeIfPresent(Bool.self, forKey: .isEstimated) ?? false
    }

    enum CodingKeys: String, CodingKey {
        case date
        case spendUsd = "spend_usd"
        case tokens
        case inputTokens = "input_tokens"
        case outputTokens = "output_tokens"
        case isEstimated = "is_estimated"
    }
}

/// One account tag's share of spend.
struct TagBreakdown: Codable, Equatable, Sendable {
    let tag: String
    let spendUsd: Double
    let percentage: Double

    init(tag: String, spendUsd: Double, percentage: Double) {
        self.tag = tag
        self.spendUsd = spendUsd
        self.percentage = percentage
    }

    enum CodingKeys: String, CodingKey {
        case tag
        case spendUsd = "spend_usd"
        case percentage
    }
}

/// One provider's share of spend in the selected analytics range.
struct ProviderBreakdown: Codable, Identifiable, Equatable, Sendable {
    let provider: String
    let spendUsd: Double
    let percentage: Double
    let quotas: [QuotaUsage]

    var id: String { provider }

    init(
        provider: String,
        spendUsd: Double,
        percentage: Double,
        quotas: [QuotaUsage] = []
    ) {
        self.provider = provider
        self.spendUsd = spendUsd
        self.percentage = percentage
        self.quotas = quotas
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        provider = try container.decodeIfPresent(String.self, forKey: .provider) ?? ""
        spendUsd = try container.decodeIfPresent(Double.self, forKey: .spendUsd) ?? 0
        percentage = try container.decodeIfPresent(Double.self, forKey: .percentage) ?? 0
        quotas = try container.decodeIfPresent([QuotaUsage].self, forKey: .quotas) ?? []
    }

    enum CodingKeys: String, CodingKey {
        case provider
        case spendUsd = "spend_usd"
        case percentage
        case quotas
    }
}

/// Mirrors `GET /api/v1/analytics`.
struct AnalyticsResponse: Codable, Equatable, Sendable {
    let range: String
    let totalSpendUsd: Double
    let totalTokens: Int
    let totalInputTokens: Int
    let totalOutputTokens: Int
    let isEstimated: Bool
    let tokensPerDollar: Double
    let dailyData: [DailyDataPoint]
    let providerBreakdown: [ProviderBreakdown]
    let providerUsage: [ProviderUsage]
    let tagBreakdown: [TagBreakdown]

    init(
        range: String,
        totalSpendUsd: Double,
        totalTokens: Int,
        totalInputTokens: Int = 0,
        totalOutputTokens: Int = 0,
        isEstimated: Bool = false,
        tokensPerDollar: Double = 0,
        dailyData: [DailyDataPoint] = [],
        providerBreakdown: [ProviderBreakdown] = [],
        providerUsage: [ProviderUsage] = [],
        tagBreakdown: [TagBreakdown] = []
    ) {
        self.range = range
        self.totalSpendUsd = totalSpendUsd
        self.totalTokens = totalTokens
        self.totalInputTokens = totalInputTokens
        self.totalOutputTokens = totalOutputTokens
        self.isEstimated = isEstimated
        self.tokensPerDollar = tokensPerDollar
        self.dailyData = dailyData
        self.providerBreakdown = providerBreakdown
        self.providerUsage = providerUsage
        self.tagBreakdown = tagBreakdown
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        range = try container.decodeIfPresent(String.self, forKey: .range) ?? ""
        totalSpendUsd = try container.decodeIfPresent(Double.self, forKey: .totalSpendUsd) ?? 0
        totalTokens = try container.decodeIfPresent(Int.self, forKey: .totalTokens) ?? 0
        totalInputTokens = try container.decodeIfPresent(Int.self, forKey: .totalInputTokens) ?? 0
        totalOutputTokens = try container.decodeIfPresent(Int.self, forKey: .totalOutputTokens) ?? 0
        isEstimated = try container.decodeIfPresent(Bool.self, forKey: .isEstimated) ?? false
        tokensPerDollar = try container.decodeIfPresent(Double.self, forKey: .tokensPerDollar) ?? 0
        dailyData = try container.decodeIfPresent([DailyDataPoint].self, forKey: .dailyData) ?? []
        providerBreakdown = try container.decodeIfPresent([ProviderBreakdown].self, forKey: .providerBreakdown) ?? []
        providerUsage = try container.decodeIfPresent([ProviderUsage].self, forKey: .providerUsage) ?? []
        tagBreakdown = try container.decodeIfPresent([TagBreakdown].self, forKey: .tagBreakdown) ?? []
    }

    enum CodingKeys: String, CodingKey {
        case range
        case totalSpendUsd = "total_spend_usd"
        case totalTokens = "total_tokens"
        case totalInputTokens = "total_input_tokens"
        case totalOutputTokens = "total_output_tokens"
        case isEstimated = "is_estimated"
        case tokensPerDollar = "tokens_per_dollar"
        case dailyData = "daily_data"
        case providerBreakdown = "provider_breakdown"
        case providerUsage = "provider_usage"
        case tagBreakdown = "tag_breakdown"
    }
}

// MARK: - History API models

/// Server-computed usage statistics over a history range.
struct UsageAnalytics: Codable, Equatable, Sendable {
    let totalUsed: Double
    let avgDailyUsage: Double
    let daysUntilExhaustion: Double?
    let unit: String

    enum CodingKeys: String, CodingKey {
        case totalUsed = "total_used"
        case avgDailyUsage = "avg_daily_usage"
        case daysUntilExhaustion = "days_until_exhaustion"
        case unit
    }
}

/// Mirrors `GET /api/v1/accounts/{id}/history`.
///
/// `usageAnalytics` is computed on the server and required by the client.
struct HistoryResponse: Codable, Sendable {
    let accountID: String
    let range: String
    let points: [Snapshot]
    let usageAnalytics: UsageAnalytics?

    init(
        accountID: String,
        range: String,
        points: [Snapshot],
        usageAnalytics: UsageAnalytics? = nil
    ) {
        self.accountID = accountID
        self.range = range
        self.points = points
        self.usageAnalytics = usageAnalytics
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        accountID = try container.decodeIfPresent(String.self, forKey: .accountID) ?? ""
        range = try container.decodeIfPresent(String.self, forKey: .range) ?? ""
        points = try container.decodeIfPresent([Snapshot].self, forKey: .points) ?? []
        usageAnalytics = try container.decodeIfPresent(UsageAnalytics.self, forKey: .usageAnalytics)
    }

    enum CodingKeys: String, CodingKey {
        case accountID = "account_id"
        case range
        case points
        case usageAnalytics = "usage_analytics"
    }
}

// MARK: - Presentation helpers

struct ProviderGroup: Identifiable, Sendable {
    let id: String
    let title: String
    let accounts: [AccountSummary]
}

enum ProviderCatalog {
    static let order = ["ollama", "deepseek", "qwen_token_plan", "kimi", "mimo", "minimax", "zai", "kimi_coding", "opencode_go", "mistral", "openai_codex", "openrouter", "openai", "antigravity", "siliconflow", "xai", "anthropic"]

    static func title(for provider: String) -> String {
        switch provider {
        case "ollama":
            return "Ollama"
        case "deepseek":
            return "DeepSeek"
        case "qwen_token_plan":
            return "QwenCloud"
        case "kimi":
            return "Kimi"
        case "mimo":
            return "Xiaomi MiMo"
        case "minimax":
            return "MiniMax"
        case "zai":
            return "Z.ai"
        case "kimi_coding":
            return "Kimi For Coding"
        case "opencode_go":
            return "OpenCode Go"
        case "mistral":
            return "Mistral"
        case "openai_codex":
            return "OpenAI Codex"
        case "openrouter":
            return "OpenRouter"
        case "openai":
            return "OpenAI API"
        case "antigravity":
            return "Antigravity"
        case "siliconflow":
            return "SiliconFlow"
        case "xai":
            return "xAI (Grok)"
        case "anthropic":
            return "Anthropic"
        default:
            return provider
        }
    }

    /// Display ordering: the user's custom order (when non-empty) or `order`,
    /// with unknown providers sorted last.
    static func sortedProviders(present: Set<String>, customOrder: [String] = []) -> [String] {
        let effectiveOrder = customOrder.isEmpty ? order : customOrder
        let known = effectiveOrder.filter { present.contains($0) }
        let rest = present.filter { !effectiveOrder.contains($0) }.sorted()
        return known + rest
    }

    /// Provider accent, matching the dashboard CSS palette.
    static func accent(for provider: String) -> Color {
        switch provider {
        case "ollama":
            return Color(red: 0xF9 / 255.0, green: 0x73 / 255.0, blue: 0x16 / 255.0)
        case "deepseek":
            return Color(red: 0x3B / 255.0, green: 0x82 / 255.0, blue: 0xF6 / 255.0)
        case "qwen_token_plan":
            return Color(red: 0xA8 / 255.0, green: 0x55 / 255.0, blue: 0xF7 / 255.0)
        case "kimi":
            return Color(red: 0x63 / 255.0, green: 0x66 / 255.0, blue: 0xF1 / 255.0)
        case "mimo":
            return Color(red: 0x0D / 255.0, green: 0x94 / 255.0, blue: 0x88 / 255.0)
        case "minimax":
            return Color(red: 0xDB / 255.0, green: 0x27 / 255.0, blue: 0x77 / 255.0)
        case "zai":
            return Color(red: 0x16 / 255.0, green: 0xA3 / 255.0, blue: 0x4A / 255.0)
        case "kimi_coding":
            return Color(red: 0x4F / 255.0, green: 0x46 / 255.0, blue: 0xE5 / 255.0)
        case "opencode_go":
            return Color(red: 0xF4 / 255.0, green: 0x3F / 255.0, blue: 0x5E / 255.0)
        case "mistral":
            return Color(red: 0xFF / 255.0, green: 0x82 / 255.0, blue: 0x05 / 255.0)
        case "openai_codex":
            return Color(red: 0x10 / 255.0, green: 0xA3 / 255.0, blue: 0x7F / 255.0)
        case "openrouter":
            return Color(red: 0x7C / 255.0, green: 0x3A / 255.0, blue: 0xED / 255.0)
        case "openai":
            return Color(red: 0x05 / 255.0, green: 0x96 / 255.0, blue: 0x69 / 255.0)
        case "antigravity":
            return Color(red: 0x25 / 255.0, green: 0x63 / 255.0, blue: 0xEB / 255.0)
        case "siliconflow":
            return Color(red: 0x8B / 255.0, green: 0x5C / 255.0, blue: 0xF6 / 255.0)
        case "xai":
            return Color(red: 0x94 / 255.0, green: 0xA3 / 255.0, blue: 0xB8 / 255.0)
        case "anthropic":
            return Color(red: 0xD9 / 255.0, green: 0x77 / 255.0, blue: 0x57 / 255.0)
        default:
            return Color(red: 0x64 / 255.0, green: 0x74 / 255.0, blue: 0x8B / 255.0)
        }
    }

    /// Asset name under Resources/Icons, converted from devicons.io (MIT).
    /// `nil` lets callers fall back to the accent dot or a short code.
    static func icon(for provider: String) -> String? {
        switch provider {
        case "ollama":
            return "ollama"
        case "deepseek":
            return "deepseek"
        case "qwen_token_plan":
            return "qwen"
        case "kimi", "kimi_coding":
            return "kimi"
        case "mimo":
            return "xiaomimimo"
        case "minimax":
            return "minimax"
        case "zai":
            return "zai"
        case "opencode_go":
            return "opencode"
        case "mistral":
            return "mistral"
        case "openai", "openai_codex":
            return "openai"
        case "openrouter":
            return "openrouter"
        case "antigravity":
            return "antigravity"
        case "siliconflow":
            return "siliconflow"
        case "xai":
            return "xai"
        case "anthropic":
            return "anthropic"
        default:
            return nil
        }
    }
}

extension AccountSummary {
    var hasError: Bool {
        guard let latest else { return false }
        return !latest.isOK
    }

    /// Distinguishes the two Ollama plan shapes (and other providers) in the UI.
    var planLabel: String? {
        guard let latest, latest.isOK else { return nil }
        switch latest.unit {
        case "PERCENT":
            return "Time limit"
        case "USD", "CNY":
            return latest.limitTotal == nil ? "Prepaid" : "Credit plan"
        default:
            return nil
        }
    }

    /// Names the lowest quota window when it is the reason for the warning.
    var warningSubject: String? {
        guard isWarning, warnThreshold != nil, let latest, latest.isOK else {
            return nil
        }

        let unit = latest.unit
        var lowestLabel: String?
        var lowestRemaining = latest.remaining

        for window in latest.windows where window.unit == unit {
            guard let remaining = window.remaining else { continue }
            if let current = lowestRemaining {
                if remaining < current {
                    lowestRemaining = remaining
                    lowestLabel = window.label
                }
            } else {
                lowestRemaining = remaining
                lowestLabel = window.label
            }
        }

        if let lowestLabel {
            return "\(lowestLabel) is below the warning threshold"
        }
        return "Below the warning threshold"
    }
}
