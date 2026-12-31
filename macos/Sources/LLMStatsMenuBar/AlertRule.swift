import Foundation

/// A client-side notification rule for one account, mirroring the Android model.
enum AlertType: String, Codable, CaseIterable, Identifiable, Sendable {
    case percentThreshold = "PERCENT_THRESHOLD"
    case quotaExhausted = "QUOTA_EXHAUSTED"
    case dailySummary = "DAILY_SUMMARY"
    case weeklySummary = "WEEKLY_SUMMARY"

    var id: String { rawValue }
}

struct AlertRule: Codable, Identifiable, Equatable, Sendable {
    let id: String
    let accountID: String
    let type: AlertType
    let threshold: Double
    var enabled: Bool
    var lastTriggeredAt: Int64?

    init(
        id: String,
        accountID: String,
        type: AlertType,
        threshold: Double = 0,
        enabled: Bool = true,
        lastTriggeredAt: Int64? = nil
    ) {
        self.id = id
        self.accountID = accountID
        self.type = type
        self.threshold = threshold
        self.enabled = enabled
        self.lastTriggeredAt = lastTriggeredAt
    }
}

/// Returns the alerts evaluated by the server for a fresh summary.
enum AlertEvaluator {
    static func evaluate(summary: Summary) -> [ActiveAlert] {
        summary.activeAlerts
    }
}
