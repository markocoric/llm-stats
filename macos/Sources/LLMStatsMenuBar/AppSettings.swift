import Foundation

/// What the compact menu bar badge shows.
enum MenuBarBadgeMode: String, CaseIterable, Identifiable {
    case total
    case preferredProvider
    case lowestPercent
    case account

    var id: String { rawValue }

    var title: String {
        switch self {
        case .total:
            return "Total balance"
        case .preferredProvider:
            return "Preferred provider"
        case .lowestPercent:
            return "Lowest remaining %"
        case .account:
            return "Specific account"
        }
    }
}

/// UserDefaults-backed preferences plus development environment overrides.
enum AppSettings {
    static let defaultServerURL = "http://localhost:8080"
    static let defaultRefreshInterval: TimeInterval = 300
    static let allowedRefreshIntervals: [TimeInterval] = [60, 300, 900]

    private static let serverURLKey = "serverBaseURL"
    private static let refreshIntervalKey = "refreshIntervalSeconds"
    private static let showBalanceKey = "showBalanceInMenuBar"
    private static let menuBarBadgeModeKey = "menuBarBadgeMode"
    private static let preferredProviderKey = "preferredProvider"
    private static let preferredAccountIDKey = "preferredAccountID"
    private static let alertsEnabledKey = "alertsEnabled"
    private static let alertRulesKey = "alertRules.v1"
    private static let budgetsKey = "budgets.v1"
    private static let customProviderOrderKey = "customProviderOrder"
    private static let cachedSummaryKey = "cachedSummary.v1"

    static func registerDefaults() {
        UserDefaults.standard.register(defaults: [
            serverURLKey: defaultServerURL,
            refreshIntervalKey: defaultRefreshInterval,
            showBalanceKey: true,
            menuBarBadgeModeKey: MenuBarBadgeMode.total.rawValue,
            preferredProviderKey: "",
            preferredAccountIDKey: "",
            alertsEnabledKey: true,
        ])
    }

    static var serverURL: String {
        get { UserDefaults.standard.string(forKey: serverURLKey) ?? defaultServerURL }
        set { UserDefaults.standard.set(newValue, forKey: serverURLKey) }
    }

    static var refreshInterval: TimeInterval {
        get {
            let value = UserDefaults.standard.double(forKey: refreshIntervalKey)
            return value > 0 ? value : defaultRefreshInterval
        }
        set { UserDefaults.standard.set(newValue, forKey: refreshIntervalKey) }
    }

    static var showBalanceInMenuBar: Bool {
        get { UserDefaults.standard.bool(forKey: showBalanceKey) }
        set { UserDefaults.standard.set(newValue, forKey: showBalanceKey) }
    }

    static var menuBarBadgeMode: MenuBarBadgeMode {
        get {
            let raw = UserDefaults.standard.string(forKey: menuBarBadgeModeKey) ?? ""
            return MenuBarBadgeMode(rawValue: raw) ?? .total
        }
        set { UserDefaults.standard.set(newValue.rawValue, forKey: menuBarBadgeModeKey) }
    }

    static var preferredProvider: String {
        get { UserDefaults.standard.string(forKey: preferredProviderKey) ?? "" }
        set { UserDefaults.standard.set(newValue, forKey: preferredProviderKey) }
    }

    static var preferredAccountID: String {
        get { UserDefaults.standard.string(forKey: preferredAccountIDKey) ?? "" }
        set { UserDefaults.standard.set(newValue, forKey: preferredAccountIDKey) }
    }

    static var alertsEnabled: Bool {
        get { UserDefaults.standard.bool(forKey: alertsEnabledKey) }
        set { UserDefaults.standard.set(newValue, forKey: alertsEnabledKey) }
    }

    static var alertRules: [AlertRule] {
        get {
            guard let data = UserDefaults.standard.data(forKey: alertRulesKey) else {
                return []
            }
            return (try? JSONDecoder().decode([AlertRule].self, from: data)) ?? []
        }
        set {
            guard let data = try? JSONEncoder().encode(newValue) else { return }
            UserDefaults.standard.set(data, forKey: alertRulesKey)
        }
    }

    static var budgets: [Budget] {
        get {
            guard let data = UserDefaults.standard.data(forKey: budgetsKey) else {
                return []
            }
            return (try? JSONDecoder().decode([Budget].self, from: data)) ?? []
        }
        set {
            guard let data = try? JSONEncoder().encode(newValue) else { return }
            UserDefaults.standard.set(data, forKey: budgetsKey)
        }
    }

    /// Manual provider order; empty means the factory order from `ProviderCatalog`.
    static var customProviderOrder: [String] {
        get {
            guard let data = UserDefaults.standard.data(forKey: customProviderOrderKey) else {
                return []
            }
            return (try? JSONDecoder().decode([String].self, from: data)) ?? []
        }
        set {
            guard let data = try? JSONEncoder().encode(newValue) else { return }
            UserDefaults.standard.set(data, forKey: customProviderOrderKey)
        }
    }

    static func resetProviderOrder() {
        UserDefaults.standard.removeObject(forKey: customProviderOrderKey)
    }

    /// Per-provider daily throttle for budget alerts.
    static func budgetAlertPosted(provider: String, on day: String) -> Bool {
        UserDefaults.standard.string(forKey: budgetAlertKey(provider)) == day
    }

    static func markBudgetAlertPosted(provider: String, on day: String) {
        UserDefaults.standard.set(day, forKey: budgetAlertKey(provider))
    }

    private static func budgetAlertKey(_ provider: String) -> String {
        "llmstats.budgetAlert.\(provider)"
    }

    /// Per-rule daily throttle for server-evaluated active alerts.
    static func serverAlertPosted(ruleID: String, on day: String) -> Bool {
        UserDefaults.standard.string(forKey: serverAlertKey(ruleID)) == day
    }

    static func markServerAlertPosted(ruleID: String, on day: String) {
        UserDefaults.standard.set(day, forKey: serverAlertKey(ruleID))
    }

    private static func serverAlertKey(_ ruleID: String) -> String {
        "llmstats.serverAlert.\(ruleID)"
    }

    // MARK: Development overrides
    //
    // These are useful when running the app from a terminal against a local
    // server. They are never persisted and never written to logs.

    static var environmentServerURL: String? {
        nonEmptyEnvironment("LLM_STATS_SERVER_URL")
    }

    static var environmentToken: String? {
        nonEmptyEnvironment("LLM_STATS_API_TOKEN")
    }

    static var environmentRefreshInterval: TimeInterval? {
        guard
            let raw = nonEmptyEnvironment("LLM_STATS_REFRESH_SECONDS"),
            let value = TimeInterval(raw),
            value.isFinite,
            value >= 30
        else {
            return nil
        }
        return value
    }

    // MARK: URL validation

    /// Accepts `host[:port][/path]` or a full http(s) URL and returns a clean
    /// base URL. A trailing `/api/v1` is stripped because the client appends it.
    static func normalizeServerURL(_ raw: String) -> URL? {
        var text = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return nil }

        if !text.contains("://") {
            let lowered = text.lowercased()
            let isLocal =
                lowered.hasPrefix("localhost") ||
                lowered.hasPrefix("127.0.0.1") ||
                lowered.hasPrefix("[::1]")
            text = (isLocal ? "http://" : "https://") + text
        }

        guard
            var components = URLComponents(string: text),
            let scheme = components.scheme?.lowercased(),
            scheme == "http" || scheme == "https",
            let host = components.host,
            !host.isEmpty
        else {
            return nil
        }

        var path = components.path.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        for suffix in ["api/v1/summary", "api/v1"] {
            if path == suffix {
                path = ""
                break
            }
            if path.hasSuffix("/" + suffix) {
                path = String(path.dropLast(suffix.count + 1))
                break
            }
        }

        components.path = path.isEmpty ? "" : "/" + path
        components.query = nil
        components.fragment = nil
        components.user = nil
        components.password = nil
        return components.url
    }

    // MARK: Last-known summary cache

    static func cachedSummary() -> Summary? {
        guard let data = UserDefaults.standard.data(forKey: cachedSummaryKey) else {
            return nil
        }
        return try? JSONDecoder().decode(Summary.self, from: data)
    }

    static func saveCachedSummary(_ summary: Summary) {
        guard let data = try? JSONEncoder().encode(summary) else { return }
        UserDefaults.standard.set(data, forKey: cachedSummaryKey)
    }

    static func clearCachedSummary() {
        UserDefaults.standard.removeObject(forKey: cachedSummaryKey)
    }

    private static func nonEmptyEnvironment(_ key: String) -> String? {
        guard
            let value = ProcessInfo.processInfo.environment[key]?
                .trimmingCharacters(in: .whitespacesAndNewlines),
            !value.isEmpty
        else {
            return nil
        }
        return value
    }
}
