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

    /// Locale-independent currency text for the menu bar badge.
    ///
    /// The badge is the one place where the exact characters matter: the same
    /// value must render identically on the Mac and on the phone, so the shared
    /// cross-platform vectors in `tests/badge-cases.json` can pin it. A
    /// localized `.currency(code:)` formatter would emit `$49.59` in en-US and
    /// `49,59 US$` in sr-RS, which makes the number unverifiable and changes
    /// width per locale, so the compact form is built explicitly here.
    ///
    /// Significant-digit rule: `>= 100` whole units, `>= 10` one decimal,
    /// otherwise two decimals.
    static func compactCurrency(_ value: Double, code: String) -> String {
        guard value.isFinite else { return "— \(code)" }
        let digits = value >= 100 ? 0 : (value >= 10 ? 1 : 2)
        return "\(fixed(value, digits: digits)) \(code)"
    }

    /// Rounds to a fixed number of decimals and renders with a mandatory "."
    /// decimal separator (never the device locale), including when `digits` is
    /// zero. Built by hand rather than with `String(format:)` or a `NumberFormat`
    /// because both consult the current locale, and the whole point of this
    /// helper is that the characters are identical on every device — which is
    /// also what the Kotlin client mirrors.
    private static func fixed(_ value: Double, digits: Int) -> String {
        let scale = pow(10.0, Double(digits))
        let rounded = (value * scale).rounded(.toNearestOrAwayFromZero)
        let negative = rounded < 0
        let magnitude = Swift.abs(rounded)

        // Integer arithmetic keeps the output free of locale and of float
        // formatting surprises (1e21 would otherwise print in scientific form).
        if !magnitude.isFinite || magnitude >= 1e15 {
            return "\(negative ? "-" : "")\(String(format: "%.0f", magnitude))"
        }

        let scaled = Int(magnitude)
        let scaleInt = Int(scale)
        let integerPart = scaled / scaleInt
        let fractionPart = scaled % scaleInt

        var output = (negative ? "-" : "") + String(integerPart)
        guard digits > 0 else { return output }
        var fraction = String(fractionPart)
        while fraction.count < digits { fraction = "0" + fraction }
        return "\(output).\(fraction)"
    }

    static func compact(_ value: Double) -> String {
        value.formatted(.number.notation(.compactName).precision(.fractionLength(0...1)))
    }

    static func currency(_ value: Double, code: String) -> String {
        value.formatted(.currency(code: code).precision(.fractionLength(0...2)))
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
