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

/// A rule whose conditions currently hold, paired with its account.
struct TriggeredAlert: Sendable {
    let account: AccountSummary
    let rule: AlertRule
}

/// Result of choosing between server-evaluated and locally evaluated alerts.
struct AlertEvaluation: Sendable {
    let serverAlerts: [ActiveAlert]
    let localAlerts: [TriggeredAlert]
}

/// Pure evaluation of smart alert rules against a fresh summary.
///
/// Non-recurring quota rules are re-armed by a 24-hour cooldown after firing, so
/// a periodic poll cannot buzz repeatedly while a quota sits at its threshold.
/// Summary rules use their own 24-hour or 7-day interval.
enum AlertEvaluator {
    static let dayMillis: Int64 = 24 * 60 * 60 * 1000
    static let weekMillis: Int64 = 7 * dayMillis

    static func nowMillis(_ date: Date = Date()) -> Int64 {
        Int64(date.timeIntervalSince1970 * 1000)
    }

    /// Prefers the server's `active_alerts` when present; older servers omit
    /// the field and fall back to local rule evaluation.
    static func evaluate(
        summary: Summary,
        rules: [AlertRule],
        now: Int64
    ) -> AlertEvaluation {
        if !summary.activeAlerts.isEmpty {
            return AlertEvaluation(serverAlerts: summary.activeAlerts, localAlerts: [])
        }
        return AlertEvaluation(
            serverAlerts: [],
            localAlerts: triggeredAlerts(summary: summary, rules: rules, now: now)
        )
    }

    static func triggeredAlerts(
        summary: Summary,
        rules: [AlertRule],
        now: Int64
    ) -> [TriggeredAlert] {
        var triggered: [TriggeredAlert] = []

        for account in summary.accounts {
            guard account.enabled, let snapshot = account.latest, snapshot.isOK else {
                continue
            }

            for rule in rules where rule.accountID == account.id && rule.enabled {
                guard shouldTrigger(rule: rule, snapshot: snapshot, now: now) else {
                    continue
                }
                var updated = rule
                updated.lastTriggeredAt = now
                triggered.append(TriggeredAlert(account: account, rule: updated))
            }
        }
        return triggered
    }

    static func shouldTrigger(rule: AlertRule, snapshot: Snapshot, now: Int64) -> Bool {
        let lastTriggered = rule.lastTriggeredAt ?? 0
        let elapsed = now - lastTriggered

        switch rule.type {
        case .percentThreshold:
            guard
                let remaining = snapshot.remaining,
                let limit = snapshot.limitTotal,
                remaining.isFinite,
                limit.isFinite,
                limit > 0
            else {
                return false
            }
            let percent = (remaining / limit) * 100
            return percent <= rule.threshold && elapsed >= dayMillis

        case .quotaExhausted:
            guard let remaining = snapshot.remaining else { return false }
            return remaining <= 0 && elapsed >= dayMillis

        case .dailySummary:
            return elapsed >= dayMillis

        case .weeklySummary:
            return elapsed >= weekMillis
        }
    }
}
