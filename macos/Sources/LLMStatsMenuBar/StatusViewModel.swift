import AppKit
import Foundation
import Observation
import ServiceManagement
import os

private let logger = Logger(subsystem: "com.llmstats.menubar", category: "status")

@MainActor
@Observable
final class StatusViewModel {
    static let shared = StatusViewModel()

    // MARK: Editable settings

    var serverURL: String
    var token: String
    var refreshInterval: TimeInterval
    var showBalanceInMenuBar: Bool
    var menuBarBadgeMode: MenuBarBadgeMode
    var preferredProvider: String
    var preferredAccountID: String
    var alertsEnabled: Bool
    var alertRules: [AlertRule]
    var launchAtLogin: Bool

    // MARK: Server state

    private(set) var summary: Summary?
    private(set) var isFetching = false
    private(set) var isRefreshing = false
    private(set) var lastError: String?
    private(set) var lastUpdated: Date?

    @ObservationIgnored private let client = APIClient()
    @ObservationIgnored private var pollTask: Task<Void, Never>?

    init() {
        AppSettings.registerDefaults()

        let startupError: String?

        serverURL = AppSettings.environmentServerURL ?? AppSettings.serverURL

        if let environmentToken = AppSettings.environmentToken {
            token = environmentToken
            startupError = nil
        } else {
            do {
                token = try KeychainStore.loadToken() ?? ""
                startupError = nil
            } catch {
                token = ""
                startupError = "Could not read the API token from Keychain: \(error.localizedDescription)"
            }
        }

        refreshInterval =
            AppSettings.environmentRefreshInterval ?? AppSettings.refreshInterval
        showBalanceInMenuBar = AppSettings.showBalanceInMenuBar
        menuBarBadgeMode = AppSettings.menuBarBadgeMode
        preferredProvider = AppSettings.preferredProvider
        preferredAccountID = AppSettings.preferredAccountID
        alertsEnabled = AppSettings.alertsEnabled
        alertRules = AppSettings.alertRules

        let cachedSummary = AppSettings.cachedSummary()
        summary = cachedSummary
        lastUpdated = cachedSummary.flatMap { Format.date(from: $0.generatedAt) }
        lastError = startupError

        launchAtLogin = SMAppService.mainApp.status == .enabled

        startPolling()
    }

    // MARK: Derived state

    var isConfigured: Bool {
        !token.isEmpty && AppSettings.normalizeServerURL(serverURL) != nil
    }

    var isBundledApp: Bool {
        Bundle.main.bundleURL.pathExtension == "app"
    }

    var launchAtLoginNeedsApproval: Bool {
        launchAtLogin && SMAppService.mainApp.status == .requiresApproval
    }

    var connectionLabel: String {
        if !isConfigured { return "Not configured" }
        if lastError != nil {
            return summary == nil ? "Offline" : "Offline — showing cached data"
        }
        return "Connected"
    }

    var canRefresh: Bool {
        isConfigured && !isFetching && !isRefreshing
    }

    var menuBarSymbol: String {
        if menuBarWarning {
            return "exclamationmark.triangle.fill"
        }
        if lastError != nil {
            return "exclamationmark.triangle"
        }
        let preferred = "gauge.with.dots.needle.67percent"
        if NSImage(systemSymbolName: preferred, accessibilityDescription: nil) != nil {
            return preferred
        }
        return "chart.bar.fill"
    }

    /// In provider/account mode the warning icon tracks the selected target;
    /// global modes keep the global warning state.
    private var menuBarWarning: Bool {
        guard let summary else { return false }
        switch menuBarBadgeMode {
        case .total, .lowestPercent:
            return summary.hasWarnings
        case .preferredProvider:
            guard !preferredProvider.isEmpty else { return summary.hasWarnings }
            return summary.accounts.contains {
                $0.provider == preferredProvider && $0.isWarning
            }
        case .account:
            guard
                let account = summary.accounts.first(where: { $0.id == preferredAccountID })
            else {
                return summary.hasWarnings
            }
            return account.isWarning
        }
    }

    var menuBarBadge: String? {
        guard showBalanceInMenuBar, let summary else { return nil }
        return MenuBarBadge.value(
            mode: menuBarBadgeMode,
            summary: summary,
            preferredProvider: preferredProvider,
            preferredAccountID: preferredAccountID
        )
    }

    var pinnedProvider: String? {
        MenuBarBadge.pinnedProvider(
            mode: menuBarBadgeMode,
            summary: summary,
            preferredProvider: preferredProvider,
            preferredAccountID: preferredAccountID
        )
    }

    var availableAccounts: [AccountSummary] {
        (summary?.accounts ?? []).sorted { left, right in
            if left.sortOrder != right.sortOrder {
                return left.sortOrder < right.sortOrder
            }
            return left.label.localizedCaseInsensitiveCompare(right.label) == .orderedAscending
        }
    }

    /// Compact text summary exposed as accessibility help on the status item.
    var menuBarAccessibilitySummary: String {
        guard let summary else {
            return "LLM Stats — no data yet"
        }

        var lines = ["LLM Stats — updated \(Format.relative(summary.generatedAt))"]

        let totals = summary.totalsByCurrency.keys.sorted().compactMap { unit -> String? in
            guard let value = summary.totalsByCurrency[unit] else { return nil }
            return "\(unit) \(Format.value(value, unit: unit))"
        }
        if !totals.isEmpty {
            lines.append("Total: " + totals.joined(separator: " · "))
        }

        if summary.accounts.isEmpty {
            lines.append("No subscriptions")
            return lines.joined(separator: "\n")
        }

        for account in availableAccounts {
            let provider = ProviderCatalog.title(for: account.provider)
            guard let latest = account.latest else {
                lines.append("• \(provider) / \(account.label): no data")
                continue
            }

            if latest.isOK {
                var line = "• \(provider) / \(account.label): "
                line += Format.value(latest.remaining, unit: latest.unit)
                if account.provider == "ollama", latest.unit == "PERCENT", !latest.windows.isEmpty {
                    line += " (5h session)"
                }
                if let limit = latest.limitTotal {
                    line += " of \(Format.value(limit, unit: latest.unit))"
                }
                if let reset = latest.resetAt {
                    line += " · \(Format.reset(reset))"
                }
                if !account.enabled {
                    line += " (paused)"
                }
                if account.isWarning {
                    line += "  ⚠︎"
                }
                lines.append(line)

                for window in latest.windows {
                    if let remaining = window.remaining {
                        lines.append(
                            "   \(window.label): \(Format.value(remaining, unit: window.unit)) left"
                        )
                    }
                }
            } else {
                lines.append(
                    "• \(provider) / \(account.label): error — \(latest.errorMessage ?? "provider failed")"
                )
            }
        }

        return lines.joined(separator: "\n")
    }

    var providerGroups: [ProviderGroup] {
        let accounts = availableAccounts

        let grouped = Dictionary(grouping: accounts, by: \.provider)
        var providers = ProviderCatalog.order.filter { grouped[$0]?.isEmpty == false }
        providers += grouped.keys
            .filter { !ProviderCatalog.order.contains($0) }
            .sorted()

        if let pinned = pinnedProvider,
           let index = providers.firstIndex(of: pinned) {
            let provider = providers.remove(at: index)
            providers.insert(provider, at: 0)
        }

        return providers.compactMap { provider in
            guard let accounts = grouped[provider], !accounts.isEmpty else { return nil }
            return ProviderGroup(
                id: provider,
                title: ProviderCatalog.title(for: provider),
                accounts: accounts
            )
        }
    }

    // MARK: Polling

    func startPolling() {
        pollTask?.cancel()
        pollTask = nil

        guard isConfigured else { return }
        let interval = max(30, refreshInterval)

        pollTask = Task { [weak self] in
            while !Task.isCancelled {
                guard let self else { return }
                await self.fetchSummary()
                if Task.isCancelled { break }
                try? await Task.sleep(for: .seconds(interval))
            }
        }
    }

    func fetchSummary(showSpinner: Bool = false) async {
        guard isConfigured, !isFetching else { return }
        guard let baseURL = AppSettings.normalizeServerURL(serverURL) else {
            lastError = "Enter a valid server URL."
            return
        }

        isFetching = true
        if showSpinner { isRefreshing = true }
        defer {
            isFetching = false
            isRefreshing = false
        }

        do {
            let fetched = try await client.summary(
                baseURL: baseURL,
                token: token,
                badgeMode: menuBarBadgeMode.rawValue,
                preferredProvider: preferredProvider,
                preferredAccountID: preferredAccountID
            )
            apply(fetched)
            await syncBudgets(baseURL: baseURL)
            logger.info("Fetched summary with \(fetched.accounts.count, privacy: .public) accounts")
        } catch {
            let message = message(for: error)
            lastError = message
            logger.error("Summary fetch failed: \(message, privacy: .public)")
        }
    }

    func refreshAll() async {
        guard isConfigured, !isFetching else { return }
        guard let baseURL = AppSettings.normalizeServerURL(serverURL) else {
            lastError = "Enter a valid server URL."
            return
        }

        isFetching = true
        isRefreshing = true
        defer {
            isFetching = false
            isRefreshing = false
        }

        do {
            let fetched = try await client.refreshAll(baseURL: baseURL, token: token)
            apply(fetched)
            await syncBudgets(baseURL: baseURL)
            logger.info("Refreshed all subscriptions")
        } catch {
            let message = message(for: error)
            lastError = message
            logger.error("Refresh all failed: \(message, privacy: .public)")
        }
    }

    func refreshAccount(_ account: AccountSummary) async {
        guard isConfigured, !isFetching else { return }
        guard let baseURL = AppSettings.normalizeServerURL(serverURL) else {
            lastError = "Enter a valid server URL."
            return
        }

        isFetching = true
        isRefreshing = true
        defer {
            isFetching = false
            isRefreshing = false
        }

        do {
            let fetched = try await client.refreshAccount(
                id: account.id,
                baseURL: baseURL,
                token: token
            )
            apply(fetched)
            logger.info("Refreshed account \(account.id, privacy: .public)")
        } catch {
            let message = message(for: error)
            lastError = message
            logger.error("Account refresh failed: \(message, privacy: .public)")
        }
    }

    /// Exports the current data, preferring the server-generated file and
    /// falling back to local generation when the endpoint is unavailable.
    func exportData(format: ExportFormat) async -> Data {
        let baseURL = isConfigured ? AppSettings.normalizeServerURL(serverURL) : nil
        let manager = ExportManager(client: client)
        return await manager.export(
            format: format,
            baseURL: baseURL,
            token: token,
            summary: summary,
            alertRules: alertRules,
            budgets: AppSettings.budgets
        )
    }

    // MARK: Settings

    /// Persists settings and restarts polling. Returns a user-facing error, or
    /// `nil` on success.
    func saveSettings(
        serverURL rawURL: String,
        token rawToken: String,
        refreshInterval interval: TimeInterval,
        showBalance: Bool,
        menuBarBadgeMode: MenuBarBadgeMode,
        preferredProvider: String,
        preferredAccountID: String,
        alertsEnabled: Bool,
        alertRules: [AlertRule]
    ) -> String? {
        guard let url = AppSettings.normalizeServerURL(rawURL) else {
            return "Enter a valid http(s) server URL."
        }

        // The token is not scoped to the URL. A blank field means "keep the
        // saved token", so changing only the Base URL does not require
        // retyping the secret, and does not rewrite the Keychain either.
        let resolvedToken: String
        switch ClientToken.resolve(entered: rawToken, stored: token) {
        case .reuse(let savedToken):
            resolvedToken = savedToken
        case .replace(let enteredToken):
            do {
                try KeychainStore.saveToken(enteredToken)
            } catch {
                return "Could not save the token to Keychain: \(error.localizedDescription)"
            }
            resolvedToken = enteredToken
        case .missing:
            return "Enter the client API token."
        case .tooShort:
            return "The client API token must be at least 16 characters."
        }

        let previousServer = serverURL
        let previousBadgeMode = menuBarBadgeMode
        let previousPreferredProvider = self.preferredProvider
        let previousPreferredAccountID = self.preferredAccountID
        let interval = max(30, interval)
        let provider = ProviderCatalog.order.contains(preferredProvider) ? preferredProvider : ""

        AppSettings.serverURL = url.absoluteString
        AppSettings.refreshInterval = interval
        AppSettings.showBalanceInMenuBar = showBalance
        AppSettings.menuBarBadgeMode = menuBarBadgeMode
        AppSettings.preferredProvider = provider
        AppSettings.preferredAccountID = preferredAccountID
        AppSettings.alertsEnabled = alertsEnabled
        AppSettings.alertRules = alertRules

        serverURL = url.absoluteString
        token = resolvedToken
        refreshInterval = interval
        showBalanceInMenuBar = showBalance
        self.menuBarBadgeMode = menuBarBadgeMode
        self.preferredProvider = provider
        self.preferredAccountID = preferredAccountID
        self.alertsEnabled = alertsEnabled
        self.alertRules = alertRules

        if previousBadgeMode != menuBarBadgeMode
            || previousPreferredProvider != provider
            || previousPreferredAccountID != preferredAccountID {
            clearServerBadge()
        }

        if previousServer != url.absoluteString {
            summary = nil
            lastUpdated = nil
            AppSettings.clearCachedSummary()
        }

        lastError = nil
        startPolling()
        return nil
    }

    func openDashboard() {
        guard let url = AppSettings.normalizeServerURL(serverURL) else { return }
        NSWorkspace.shared.open(url)
    }

    /// Validates unsaved settings by performing a real summary request.
    /// Returns `nil` on success or a user-facing error message.
    func testConnection(serverURL rawURL: String, token rawToken: String) async -> String? {
        guard let url = AppSettings.normalizeServerURL(rawURL) else {
            return "Enter a valid http(s) server URL."
        }
        // Testing a URL-only change must exercise the saved token, not demand
        // that the user paste it again.
        let testToken: String
        switch ClientToken.resolve(entered: rawToken, stored: token) {
        case .reuse(let savedToken), .replace(let savedToken):
            testToken = savedToken
        case .missing:
            return "Enter the client API token."
        case .tooShort:
            return "The client API token must be at least 16 characters."
        }

        do {
            _ = try await client.summary(baseURL: url, token: testToken)
            return nil
        } catch {
            return message(for: error)
        }
    }

    /// Retries the Keychain read when no token is in memory.
    ///
    /// The first read at launch can be denied before the user has approved
    /// Keychain access. Opening Settings is a natural moment to retry, so a
    /// URL-only change does not force the user to paste the token again.
    func refreshTokenFromKeychainIfNeeded() {
        guard token.isEmpty else { return }
        guard let stored = try? KeychainStore.loadToken() else { return }

        let trimmed = stored.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }

        token = trimmed
        startPolling()
    }

    /// Registers or unregisters the app in macOS Login Items. Returns a
    /// user-facing error message, or `nil` on success.
    @discardableResult
    func setLaunchAtLogin(_ enabled: Bool) -> String? {
        guard isBundledApp else {
            launchAtLogin = false
            let message = "Launch at Login requires the bundled LLM Stats.app."
            lastError = message
            return message
        }

        do {
            if enabled {
                try SMAppService.mainApp.register()
            } else {
                try SMAppService.mainApp.unregister()
            }

            let status = SMAppService.mainApp.status
            if status == .requiresApproval {
                launchAtLogin = true
                lastError = "Approve LLM Stats in System Settings → General → Login Items."
                return nil
            }
            if enabled && status != .enabled {
                launchAtLogin = false
                let message = "macOS did not register LLM Stats for launch at login."
                lastError = message
                return message
            }

            launchAtLogin = enabled
            return nil
        } catch {
            launchAtLogin = SMAppService.mainApp.status == .enabled
            let message = "Could not update Launch at Login: \(error.localizedDescription)"
            lastError = message
            return message
        }
    }

    // MARK: Private

    /// Drops the server-rendered badge so the local fallback renders changed
    /// badge preferences immediately until the next fetch returns a fresh one.
    private func clearServerBadge() {
        guard let existing = summary, existing.badgeText != nil else { return }
        let stripped = Summary(
            generatedAt: existing.generatedAt,
            totalsByCurrency: existing.totalsByCurrency,
            hasWarnings: existing.hasWarnings,
            accounts: existing.accounts,
            badgeText: nil,
            activeAlerts: existing.activeAlerts,
            budgetAlerts: existing.budgetAlerts
        )
        summary = stripped
        AppSettings.saveCachedSummary(stripped)
    }

    private func apply(_ fetched: Summary) {
        summary = fetched
        lastUpdated = Format.date(from: fetched.generatedAt) ?? Date()
        lastError = nil
        AppSettings.saveCachedSummary(fetched)
        evaluateAlerts(for: fetched)
        evaluateBudgets(for: fetched)
    }

    /// Pulls the server-stored budgets, or uploads local budgets on first run.
    private func syncBudgets(baseURL: URL) async {
        do {
            let remote = try await client.budgets(baseURL: baseURL, token: token)
            if !remote.isEmpty {
                AppSettings.budgets = remote
            } else {
                let local = AppSettings.budgets
                for budget in local {
                    try? await client.saveBudget(budget, baseURL: baseURL, token: token)
                }
            }
        } catch {
            // Older servers have no /budgets endpoint: keep local budgets.
        }
    }

    private func evaluateBudgets(for summary: Summary) {
        guard alertsEnabled else { return }
        let alerts = BudgetChecker.checkBudgets(
            summary: summary,
            budgets: AppSettings.budgets
        )
        guard !alerts.isEmpty else { return }

        let day = Self.alertDay()
        for alert in alerts {
            if AppSettings.budgetAlertPosted(provider: alert.provider, on: day) { continue }
            let account = summary.accounts.first {
                $0.provider == alert.provider && $0.enabled
            } ?? summary.accounts.first { $0.provider == alert.provider }
            AlertNotifier.shared.postBudgetAlert(account: account, alert: alert)
            AppSettings.markBudgetAlertPosted(provider: alert.provider, on: day)
        }
    }

    private func evaluateAlerts(for summary: Summary) {
        guard alertsEnabled else { return }

        let currentRules = alertRules
        let evaluation = AlertEvaluator.evaluate(
            summary: summary,
            rules: currentRules,
            now: AlertEvaluator.nowMillis()
        )

        if !evaluation.serverAlerts.isEmpty {
            let day = Self.alertDay()
            for alert in evaluation.serverAlerts {
                guard let account = summary.accounts.first(where: { $0.id == alert.accountID }) else {
                    continue
                }
                if AppSettings.serverAlertPosted(ruleID: alert.ruleID, on: day) { continue }
                AlertNotifier.shared.post(account: account, alert: alert)
                AppSettings.markServerAlertPosted(ruleID: alert.ruleID, on: day)
            }
            return
        }

        let triggered = evaluation.localAlerts
        guard !triggered.isEmpty else { return }

        var updated = currentRules
        for item in triggered {
            AlertNotifier.shared.post(account: item.account, rule: item.rule)
            if let index = updated.firstIndex(where: { $0.id == item.rule.id }) {
                updated[index] = item.rule
            }
        }
        alertRules = updated
        AppSettings.alertRules = updated
    }

    private static func alertDay(_ date: Date = Date()) -> String {
        let formatter = ISO8601DateFormatter()
        formatter.formatOptions = [.withFullDate]
        return formatter.string(from: date)
    }

    private func message(for error: Error) -> String {
        (error as? LocalizedError)?.errorDescription ?? error.localizedDescription
    }
}
