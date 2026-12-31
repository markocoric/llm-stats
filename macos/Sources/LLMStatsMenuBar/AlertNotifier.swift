import Foundation
import UserNotifications

/// Posts smart alert notifications through the macOS notification center.
///
/// Guarded by `Bundle.main.bundleIdentifier`: a bare `swift run` executable has
/// no bundle identity for UserNotifications, while the packaged app does.
final class AlertNotifier {
    static let shared = AlertNotifier()

    private var didRequestAuthorization = false

    private init() {}

    private var isBundled: Bool {
        Bundle.main.bundleIdentifier != nil
    }

    func requestAuthorizationIfNeeded() {
        guard isBundled, !didRequestAuthorization else { return }
        didRequestAuthorization = true
        UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound]) {
            _, _ in
        }
    }

    func post(account: AccountSummary, rule: AlertRule) {
        guard isBundled else { return }
        requestAuthorizationIfNeeded()

        let content = UNMutableNotificationContent()
        content.title = account.label.isEmpty
            ? ProviderCatalog.title(for: account.provider)
            : account.label
        content.body = body(for: account, rule: rule)
        if rule.type == .percentThreshold || rule.type == .quotaExhausted {
            content.sound = .default
        }

        let request = UNNotificationRequest(
            identifier: "smart-alert-\(rule.id)",
            content: content,
            trigger: nil
        )
        UNUserNotificationCenter.current().add(request)
    }

    /// Posts one server-evaluated active alert using its pre-rendered message.
    func post(account: AccountSummary, alert: ActiveAlert) {
        guard isBundled else { return }
        requestAuthorizationIfNeeded()

        let content = UNMutableNotificationContent()
        content.title = account.label.isEmpty
            ? ProviderCatalog.title(for: account.provider)
            : account.label
        content.body = alert.message
        content.sound = .default

        let request = UNNotificationRequest(
            identifier: "server-alert-\(alert.ruleID)",
            content: content,
            trigger: nil
        )
        UNUserNotificationCenter.current().add(request)
    }

    /// Posts one notification for an exceeded budget.
    func postBudgetAlert(account: AccountSummary?, alert: BudgetAlert) {
        guard isBundled else { return }
        requestAuthorizationIfNeeded()

        let provider = ProviderCatalog.title(for: alert.provider)
        let content = UNMutableNotificationContent()
        content.title = account?.label.isEmpty == false
            ? (account?.label ?? provider)
            : provider
        content.body = alert.message
        content.sound = .default

        let request = UNNotificationRequest(
            identifier: "budget-alert-\(alert.provider)",
            content: content,
            trigger: nil
        )
        UNUserNotificationCenter.current().add(request)
    }

    private func body(for account: AccountSummary, rule: AlertRule) -> String {
        let provider = ProviderCatalog.title(for: account.provider)
        switch rule.type {
        case .percentThreshold:
            let threshold = Format.value(rule.threshold, unit: "PERCENT")
            return "\(provider) — \(threshold) or less remaining"
        case .quotaExhausted:
            return "\(provider) — quota exhausted"
        case .dailySummary:
            return "\(provider) — daily summary: \(remainingText(account))"
        case .weeklySummary:
            return "\(provider) — weekly summary: \(remainingText(account))"
        }
    }

    private func remainingText(_ account: AccountSummary) -> String {
        guard let latest = account.latest else { return "no data" }
        return "\(Format.value(latest.remaining, unit: latest.unit)) remaining"
    }
}
