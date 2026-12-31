import Foundation

/// Pure menu bar badge calculation, kept separate from the observable model so
/// it can be compiled and checked without AppKit/Keychain/ServiceManagement.
enum MenuBarBadge {
    static func value(
        mode: MenuBarBadgeMode,
        summary: Summary,
        preferredProvider: String,
        preferredAccountID: String
    ) -> String? {
        // Prefer the server-rendered badge when present; older servers omit it
        // and fall through to the local calculation below.
        if let badgeText = summary.badgeText {
            return badgeText
        }

        switch mode {
        case .total:
            return totalBadge(summary)

        case .lowestPercent:
            return lowestPercentBadge(summary) ?? totalBadge(summary)

        case .preferredProvider:
            guard
                !preferredProvider.isEmpty,
                let value = providerBadge(preferredProvider, summary: summary)
            else {
                return totalBadge(summary)
            }
            return "\(shortProviderCode(preferredProvider)) \(value)"

        case .account:
            guard
                !preferredAccountID.isEmpty,
                let account = summary.accounts.first(where: { $0.id == preferredAccountID }),
                let value = accountBadge(account)
            else {
                return totalBadge(summary)
            }
            return "\(shortProviderCode(account.provider)) \(value)"
        }
    }

    /// The provider pinned first in the popover. In account mode the account's
    /// provider wins; otherwise the explicit preferred provider is used.
    static func pinnedProvider(
        mode: MenuBarBadgeMode,
        summary: Summary?,
        preferredProvider: String,
        preferredAccountID: String
    ) -> String? {
        if mode == .account,
           let account = summary?.accounts.first(where: { $0.id == preferredAccountID }) {
            return account.provider
        }
        return preferredProvider.isEmpty ? nil : preferredProvider
    }

    private static func totalBadge(_ summary: Summary) -> String? {
        if let usd = summary.totalsByCurrency["USD"], usd > 0 {
            return Format.compactCurrency(usd, code: "USD")
        }
        if let cny = summary.totalsByCurrency["CNY"], cny > 0 {
            return Format.compactCurrency(cny, code: "CNY")
        }
        return lowestPercentBadge(summary)
    }

    private static func lowestPercentBadge(_ summary: Summary) -> String? {
        let percentages = summary.accounts.compactMap { account -> Double? in
            guard account.enabled, let latest = account.latest else { return nil }
            return lowestPercent(latest)
        }
        return percentages.min().map(percentText)
    }

    private static func providerBadge(_ provider: String, summary: Summary) -> String? {
        let accounts = summary.accounts.filter { $0.provider == provider && $0.enabled }

        // For mixed Ollama accounts the time-limit percentage is the urgent
        // metric; choose a specific account for an exact credit balance.
        let percentages = accounts.compactMap { account -> Double? in
            guard let latest = account.latest else { return nil }
            return lowestPercent(latest)
        }
        if let lowest = percentages.min() {
            return percentText(lowest)
        }

        for code in ["USD", "CNY"] {
            var total = 0.0
            var windowValues: [String] = []

            for account in accounts {
                guard
                    let latest = account.latest,
                    latest.isOK,
                    latest.unit == code,
                    let remaining = latest.remaining,
                    remaining.isFinite
                else {
                    continue
                }
                total += remaining

                // Collect USD windows (e.g., Mistral vibe_budget)
                for window in latest.windows where window.unit == code {
                    guard let windowRemaining = window.remaining,
                          windowRemaining.isFinite else { continue }
                    // Skip if this window matches primary (dedup)
                    if representsPrimary(windowRemaining, resetAt: window.resetAt, in: latest) { continue }
                    let shortLabel = shortenWindowLabel(window.label)
                    windowValues.append("\(shortLabel): \(Format.compactCurrency(windowRemaining, code: code))")
                }
            }

            if total.isFinite, total > 0 {
                let primaryText = Format.compactCurrency(total, code: code)
                if !windowValues.isEmpty {
                    return "\(primaryText) · \(windowValues.joined(separator: " · "))"
                }
                return primaryText
            }
        }

        return nil
    }

    /// Shorten window labels for badge display (width-limited).
    private static func shortenWindowLabel(_ label: String) -> String {
        if label.localizedCaseInsensitiveContains("Vibe") { return "Vibe" }
        if label.localizedCaseInsensitiveContains("API") { return "API" }
        if label.localizedCaseInsensitiveContains("Session") { return "Session" }
        if label.localizedCaseInsensitiveContains("Weekly") { return "Weekly" }
        if label.localizedCaseInsensitiveContains("Monthly") { return "Monthly" }
        return String(label.prefix(10))
    }

    /// Badge for one account.
    ///
    /// A time-limit plan carries more than one window (Ollama: a short session
    /// plus a 7-day window), and hiding the weekly number behind a healthy
    /// session value defeats the badge, so every percentage window is shown in
    /// server order: `"98% · 75%"`. Currency accounts keep their exact balance.
    private static func accountBadge(_ account: AccountSummary) -> String? {
        guard let latest = account.latest, latest.isOK else { return nil }

        let percentages = percentWindows(of: latest)
        if percentages.count > 1 {
            return percentages.map(percentText).joined(separator: " · ")
        }
        if let single = percentages.first {
            // Whole numbers only: the menu bar has no room for a decimal, and a
            // localized formatter would print "56,3%" on some devices.
            return percentText(single)
        }

        guard let remaining = latest.remaining, remaining.isFinite else { return nil }
        let unit = latest.unit.uppercased()
        let primaryText: String
        switch unit {
        case "USD", "CNY":
            primaryText = Format.compactCurrency(remaining, code: unit)
        default:
            primaryText = Format.value(remaining, unit: latest.unit)
        }

        // For currency accounts, also show windows (e.g., Mistral vibe_budget)
        if unit == "USD" || unit == "CNY" {
            var windowValues: [String] = []
            for window in latest.windows where window.unit == unit {
                guard let windowRemaining = window.remaining, windowRemaining.isFinite else { continue }
                if representsPrimary(windowRemaining, resetAt: window.resetAt, in: latest) { continue }
                let shortLabel = shortenWindowLabel(window.label)
                windowValues.append("\(shortLabel): \(Format.compactCurrency(windowRemaining, code: unit))")
            }
            if !windowValues.isEmpty {
                return "\(primaryText) · \(windowValues.joined(separator: " · "))"
            }
        }

        return primaryText
    }

    /// Remaining percentages in display order: the primary metric (the short
    /// session window) first, then any additional PERCENT windows. Windows in
    /// other units never mix into a percentage badge.
    private static func percentWindows(of latest: Snapshot) -> [Double] {
        guard latest.isOK, latest.unit == "PERCENT" else { return [] }

        var percentages: [Double] = []
        if let remaining = latest.remaining, remaining.isFinite {
            percentages.append(remaining)
        }
        for window in latest.windows where window.unit == "PERCENT" {
            guard let remaining = window.remaining, remaining.isFinite else { continue }
            // The API already drops the window that became the primary metric;
            // guard anyway so a duplicate can never render as "98% · 98% · 75%".
            if representsPrimary(remaining, resetAt: window.resetAt, in: latest) { continue }
            percentages.append(remaining)
        }
        return percentages
    }

    /// True when a window is the same quota the primary metric already reports.
    /// Mirrors `matches_primary` in the server's API layer.
    private static func representsPrimary(
        _ remaining: Double,
        resetAt: String?,
        in latest: Snapshot
    ) -> Bool {
        guard let primary = latest.remaining, primary.isFinite else { return false }
        return abs(primary - remaining) < 0.005 && resetAt == latest.resetAt
    }

    /// Most urgent percentage on a snapshot. Mirrors the server's `is_warning`,
    /// which also scans extra windows: a nearly empty weekly limit must never be
    /// hidden behind a healthy session value.
    private static func lowestPercent(_ latest: Snapshot) -> Double? {
        percentWindows(of: latest).min()
    }

    /// Menu bar percentages use whole numbers; there is no room for decimals.
    private static func percentText(_ value: Double) -> String {
        "\(Int(value.rounded()))%"
    }

    private static func shortProviderCode(_ provider: String) -> String {
        switch provider {
        case "ollama":
            return "O"
        case "deepseek":
            return "DS"
        case "qwen_token_plan":
            return "Q"
        case "kimi":
            return "K"
        case "mimo":
            return "M"
        case "minimax":
            return "MM"
        case "zai":
            return "Z"
        case "kimi_coding":
            return "KC"
        case "opencode_go":
            return "OC"
        case "mistral":
            return "M"
        default:
            return "•"
        }
    }
}
