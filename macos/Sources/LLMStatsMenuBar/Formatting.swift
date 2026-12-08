import Foundation

/// Locale-aware display helpers shared by the menu bar and settings views.
enum Format {
    static func value(_ value: Double?, unit: String) -> String {
        guard let value, value.isFinite else { return "—" }
        switch unit.uppercased() {
        case "USD", "CNY":
            return currency(value, code: unit.uppercased())
        case "PERCENT":
            return value.formatted(.number.precision(.fractionLength(0...1))) + "%"
        case "TOKENS":
            return "\(compact(value)) tokens"
        default:
            return value.formatted(.number.precision(.fractionLength(0...2))) + " credits"
        }
    }

    static func compact(_ value: Double) -> String {
        value.formatted(.number.notation(.compactName).precision(.fractionLength(0...1)))
    }

    static func currency(_ value: Double, code: String) -> String {
        value.formatted(.currency(code: code).precision(.fractionLength(0...2)))
    }

    static func menuBarCurrency(_ value: Double, code: String) -> String {
        let digits = value >= 100 ? 0 : 1
        return value.formatted(.currency(code: code).precision(.fractionLength(digits)))
    }

    static func compactTokens(_ value: Int) -> String {
        value.formatted(.number.notation(.compactName))
    }

    static func secondary(_ balance: Double, label: String?, unit: String) -> String {
        let secondaryUnit: String
        switch label {
        case "purchased_usd":
            secondaryUnit = "USD"
        case "weekly_remaining_percent":
            secondaryUnit = "PERCENT"
        default:
            secondaryUnit = unit
        }

        let name: String
        switch label {
        case "purchased_usd":
            name = "purchased"
        case "granted_balance":
            name = "granted"
        case "voucher_balance":
            name = "vouchers"
        case "gift_balance":
            name = "gift"
        default:
            name = label ?? "secondary"
        }

        return "\(value(balance, unit: secondaryUnit)) \(name)"
    }

    static func relative(_ iso: String, now: Date = Date()) -> String {
        guard let date = date(from: iso) else { return "unknown" }
        let seconds = Int(now.timeIntervalSince(date))
        if seconds < 45 { return "just now" }
        let minutes = seconds / 60
        if minutes < 60 { return "\(minutes)m ago" }
        let hours = minutes / 60
        if hours < 24 { return "\(hours)h ago" }
        return "\(hours / 24)d ago"
    }

    static func reset(_ iso: String, now: Date = Date()) -> String {
        guard let date = date(from: iso) else { return "reset unknown" }
        let diff = date.timeIntervalSince(now)
        if diff <= 0 { return "reset due" }

        let minutes = Int(diff / 60)
        let days = minutes / 1440
        let hours = (minutes % 1440) / 60
        let mins = minutes % 60

        if days > 0 { return "resets in \(days)d \(hours)h" }
        if hours > 0 { return "resets in \(hours)h \(mins)m" }
        return "resets in \(max(1, mins))m"
    }

    static func date(from iso: String) -> Date? {
        isoWithFractional.date(from: iso) ?? isoBasic.date(from: iso)
    }

    private static let isoWithFractional: ISO8601DateFormatter = {
        let formatter = ISO8601DateFormatter()
        formatter.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        return formatter
    }()

    private static let isoBasic: ISO8601DateFormatter = {
        let formatter = ISO8601DateFormatter()
        formatter.formatOptions = [.withInternetDateTime]
        return formatter
    }()
}
