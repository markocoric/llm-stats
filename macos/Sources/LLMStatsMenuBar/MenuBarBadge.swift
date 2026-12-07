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
            return Format.menuBarCurrency(usd, code: "USD")
        }
        if let cny = summary.totalsByCurrency["CNY"], cny > 0 {
            return Format.menuBarCurrency(cny, code: "CNY")
        }
        return lowestPercentBadge(summary)
    }

    private static func lowestPercentBadge(_ summary: Summary) -> String? {
        let percentages = summary.accounts.compactMap { account -> Double? in
            guard
                account.enabled,
                let latest = account.latest,
                latest.isOK,
                latest.unit == "PERCENT"
            else {
                return nil
            }
            return latest.remaining
        }
        return percentages.min().map { "\(Int($0.rounded()))%" }
    }

    private static func providerBadge(_ provider: String, summary: Summary) -> String? {
        let accounts = summary.accounts.filter { $0.provider == provider && $0.enabled }

        // For mixed Ollama accounts the time-limit percentage is the urgent
        // metric; choose a specific account for an exact credit balance.
        let percentages = accounts.compactMap { account -> Double? in
            guard let latest = account.latest, latest.isOK, latest.unit == "PERCENT" else {
                return nil
            }
            return latest.remaining
        }
        if let lowest = percentages.min() {
            return "\(Int(lowest.rounded()))%"
        }

        for code in ["USD", "CNY"] {
            var total = 0.0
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
            }
            if total.isFinite, total > 0 {
                return Format.menuBarCurrency(total, code: code)
            }
        }

        return nil
    }

    private static func accountBadge(_ account: AccountSummary) -> String? {
        guard
            let latest = account.latest,
            latest.isOK,
            let remaining = latest.remaining
        else {
            return nil
        }
        return Format.value(remaining, unit: latest.unit)
    }

    private static func shortProviderCode(_ provider: String) -> String {
        switch provider {
        case "ollama":
            return "O"
        case "deepseek":
            return "DS"
        case "qwen_token_plan":
            return "Q"
        default:
            return "•"
        }
    }
}
