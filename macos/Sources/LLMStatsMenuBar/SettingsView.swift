import AppKit
import SwiftUI

struct SettingsView: View {
    @Bindable var model: StatusViewModel

    @State private var serverURL = ""
    @State private var token = ""
    @State private var refreshInterval: TimeInterval = AppSettings.defaultRefreshInterval
    @State private var showBalance = true
    @State private var menuBarBadgeMode: MenuBarBadgeMode = .total
    @State private var preferredProvider = ""
    @State private var preferredAccountID = ""
    @State private var alertsEnabled = true
    @State private var alertRules: [AlertRule] = []
    @State private var launchAtLogin = false
    @State private var showProviderOrder = false

    @State private var statusMessage: String?
    @State private var statusIsError = false
    @State private var isTesting = false

    var body: some View {
        Form {
            Section("Server") {
                TextField(
                    "Base URL",
                    text: $serverURL,
                    prompt: Text(AppSettings.defaultServerURL)
                )
                .autocorrectionDisabled()

                SecureField("Client API token", text: $token)

                Text(
                    "The token is stored in the macOS Keychain. Changing only the Base URL keeps the saved token; type a new one only to replace it. Provider API keys remain on the server."
                )
                .font(.caption)
                .foregroundStyle(.secondary)
            }

            Section("Display") {
                Picker("Refresh interval", selection: $refreshInterval) {
                    Text("1 minute").tag(60.0)
                    Text("5 minutes").tag(300.0)
                    Text("15 minutes").tag(900.0)
                }
            }

            Section("Menu bar") {
                Toggle("Show balance in menu bar", isOn: $showBalance)

                Picker("Menu bar value", selection: $menuBarBadgeMode) {
                    ForEach(MenuBarBadgeMode.allCases) { mode in
                        Text(mode.title).tag(mode)
                    }
                }

                Button("Provider order…") {
                    showProviderOrder = true
                }

                Picker("Pin provider first", selection: $preferredProvider) {
                    Text("Automatic").tag("")
                    ForEach(ProviderCatalog.order, id: \.self) { provider in
                        Text(ProviderCatalog.title(for: provider)).tag(provider)
                    }
                }

                if menuBarBadgeMode == .preferredProvider && preferredProvider.isEmpty {
                    Text("Choose a provider, or the badge falls back to the total balance.")
                        .font(.caption)
                        .foregroundStyle(.orange)
                }

                if menuBarBadgeMode == .account {
                    Picker("Account", selection: $preferredAccountID) {
                        Text("Choose an account").tag("")
                        ForEach(model.availableAccounts) { account in
                            Text(
                                "\(account.label) · \(ProviderCatalog.title(for: account.provider))"
                            )
                            .tag(account.id)
                        }
                        if !preferredAccountID.isEmpty &&
                            !model.availableAccounts.contains(where: { $0.id == preferredAccountID }) {
                            Text("Saved account (not currently loaded)")
                                .tag(preferredAccountID)
                        }
                    }
                    .disabled(model.availableAccounts.isEmpty)

                    if model.availableAccounts.isEmpty {
                        Text("No accounts are loaded yet. Add one in the dashboard.")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    } else if preferredAccountID.isEmpty {
                        Text("Choose an account, or the badge falls back to the total balance.")
                            .font(.caption)
                            .foregroundStyle(.orange)
                    }
                }

                Text(
                    "Provider and lowest-percent modes show the single most urgent time-limit percentage. Specific account mode lists every window of that account, session then weekly (Ollama: 98% · 75%), and prefixes the value with O, DS or Q. The pinned provider is shown first in the popover; hover the menu bar icon for the full breakdown with reset times."
                )
                .font(.caption)
                .foregroundStyle(.secondary)
            }

            Section("Notifications") {
                Toggle("Smart alerts", isOn: $alertsEnabled)

                if model.availableAccounts.isEmpty {
                    Text("No accounts are loaded yet. Sync once to configure alerts.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                } else {
                    ForEach(model.availableAccounts) { account in
                        DisclosureGroup(
                            account.label.isEmpty
                                ? ProviderCatalog.title(for: account.provider)
                                : account.label
                        ) {
                            ForEach(alertPresets) { preset in
                                Toggle(isOn: alertBinding(accountID: account.id, preset: preset)) {
                                    VStack(alignment: .leading, spacing: 1) {
                                        Text(preset.title)
                                        Text(preset.subtitle)
                                            .font(.caption)
                                            .foregroundStyle(.secondary)
                                    }
                                }
                            }
                        }
                    }
                }

                Text(
                    "Alerts fire after a successful sync. Threshold and exhausted alerts repeat at most once a day; summaries use their own 24-hour or 7-day interval."
                )
                .font(.caption)
                .foregroundStyle(.secondary)
            }

            Section("Export") {
                HStack(spacing: 10) {
                    Button("Export JSON") { export(.json) }
                    Button("Export CSV") { export(.csv) }
                    Spacer(minLength: 0)
                }
                Text("Accounts, latest snapshots, alert rules and budgets (no token).")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }

            Section("General") {
                Toggle("Launch at login", isOn: $launchAtLogin)
                    .disabled(!model.isBundledApp)

                if !model.isBundledApp {
                    Text("Available when running the bundled LLM Stats.app.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                } else if model.launchAtLoginNeedsApproval {
                    Text("Approve LLM Stats in System Settings → General → Login Items.")
                        .font(.caption)
                        .foregroundStyle(.orange)
                }
            }

            Section {
                HStack(spacing: 10) {
                    Button("Save") { save() }
                        .keyboardShortcut(.defaultAction)

                    Button(isTesting ? "Testing…" : "Test connection") { test() }
                        .disabled(isTesting)

                    Spacer(minLength: 0)

                    if let statusMessage {
                        Text(statusMessage)
                            .font(.caption)
                            .foregroundStyle(statusIsError ? .red : .green)
                            .lineLimit(2)
                            .multilineTextAlignment(.trailing)
                    }
                }

                HStack {
                    Button("Open Dashboard") { model.openDashboard() }
                    Spacer()
                    Text("LLM Stats \(appVersion)")
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                }

                HStack(spacing: 8) {
                    Image(systemName: "info.circle")
                        .foregroundStyle(.secondary)
                    VStack(alignment: .leading, spacing: 1) {
                        Text("Provider icons")
                        Text("From devicons.io (MIT License)")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                    Spacer(minLength: 0)
                }
                .contentShape(Rectangle())
                .onTapGesture { openProviderIcons() }
            }
        }
        .formStyle(.grouped)
        .frame(
            minWidth: 480,
            idealWidth: 480,
            maxWidth: .infinity,
            minHeight: 520,
            maxHeight: .infinity
        )
        .onAppear(perform: load)
        .sheet(isPresented: $showProviderOrder) {
            ProviderOrderView(model: model)
        }
    }

    private func load() {
        // A Keychain read denied at launch must not leave the field empty and
        // turn a URL-only edit into a token prompt.
        model.refreshTokenFromKeychainIfNeeded()

        serverURL = model.serverURL
        token = model.token
        refreshInterval = AppSettings.allowedRefreshIntervals.contains(model.refreshInterval)
            ? model.refreshInterval
            : AppSettings.defaultRefreshInterval
        showBalance = model.showBalanceInMenuBar
        menuBarBadgeMode = model.menuBarBadgeMode
        preferredProvider = model.preferredProvider
        preferredAccountID = model.preferredAccountID
        alertsEnabled = model.alertsEnabled
        alertRules = model.alertRules
        launchAtLogin = model.launchAtLogin
    }

    private func save() {
        statusMessage = nil

        if let error = model.saveSettings(
            serverURL: serverURL,
            token: token,
            refreshInterval: refreshInterval,
            showBalance: showBalance,
            menuBarBadgeMode: menuBarBadgeMode,
            preferredProvider: preferredProvider,
            preferredAccountID: preferredAccountID,
            alertsEnabled: alertsEnabled,
            alertRules: alertRules
        ) {
            statusMessage = error
            statusIsError = true
            return
        }

        if launchAtLogin != model.launchAtLogin {
            if let error = model.setLaunchAtLogin(launchAtLogin) {
                statusMessage = error
                statusIsError = true
                return
            }
        }

        if model.launchAtLoginNeedsApproval {
            statusMessage = "Approve LLM Stats in System Settings → Login Items."
            statusIsError = false
            return
        }

        serverURL = model.serverURL
        token = model.token
        refreshInterval = model.refreshInterval
        showBalance = model.showBalanceInMenuBar
        menuBarBadgeMode = model.menuBarBadgeMode
        preferredProvider = model.preferredProvider
        preferredAccountID = model.preferredAccountID
        alertsEnabled = model.alertsEnabled
        alertRules = model.alertRules
        launchAtLogin = model.launchAtLogin

        statusMessage = "Saved."
        statusIsError = false
    }

    private func test() {
        isTesting = true
        statusMessage = "Testing connection…"
        statusIsError = false

        Task {
            let error = await model.testConnection(serverURL: serverURL, token: token)
            isTesting = false
            if let error {
                statusMessage = error
                statusIsError = true
            } else {
                statusMessage = "Connection OK."
                statusIsError = false
            }
        }
    }

    private func export(_ format: ExportFormat) {
        Task {
            do {
                let data = try await model.exportData(format: format)
                await MainActor.run {
                    let panel = NSSavePanel()
                    panel.nameFieldStringValue = "llm-stats-export.\(format.rawValue)"
                    panel.canCreateDirectories = true
                    guard panel.runModal() == .OK, let url = panel.url else { return }
                    do {
                        try data.write(to: url)
                        statusMessage = "Export saved."
                        statusIsError = false
                    } catch {
                        statusMessage = "Export failed: \(error.localizedDescription)"
                        statusIsError = true
                    }
                }
            } catch {
                await MainActor.run {
                    statusMessage = "Export failed: \(error.localizedDescription)"
                    statusIsError = true
                }
            }
        }
    }

    private var appVersion: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String
            ?? "1.1.2"
    }

    private func openProviderIcons() {
        guard let url = URL(string: "https://devicons.io") else { return }
        NSWorkspace.shared.open(url)
    }

    private func ruleID(accountID: String, preset: AlertPreset) -> String {
        "\(accountID):\(preset.id)"
    }

    private func alertBinding(accountID: String, preset: AlertPreset) -> Binding<Bool> {
        Binding(
            get: {
                alertRules.first { $0.id == ruleID(accountID: accountID, preset: preset) }?
                    .enabled ?? false
            },
            set: { enabled in
                let id = ruleID(accountID: accountID, preset: preset)
                if let index = alertRules.firstIndex(where: { $0.id == id }) {
                    alertRules[index].enabled = enabled
                } else if enabled {
                    alertRules.append(
                        AlertRule(
                            id: id,
                            accountID: accountID,
                            type: preset.type,
                            threshold: preset.threshold,
                            enabled: true
                        )
                    )
                }
            }
        )
    }
}

private struct AlertPreset: Identifiable {
    let id: String
    let title: String
    let subtitle: String
    let type: AlertType
    let threshold: Double
}

private let alertPresets: [AlertPreset] = [
    AlertPreset(
        id: "percent:25",
        title: "Below 25%",
        subtitle: "Notify when remaining quota is 25% or less.",
        type: .percentThreshold,
        threshold: 25
    ),
    AlertPreset(
        id: "percent:10",
        title: "Below 10%",
        subtitle: "Notify when remaining quota is 10% or less.",
        type: .percentThreshold,
        threshold: 10
    ),
    AlertPreset(
        id: "percent:5",
        title: "Below 5%",
        subtitle: "Notify when remaining quota is 5% or less.",
        type: .percentThreshold,
        threshold: 5
    ),
    AlertPreset(
        id: "quota_exhausted",
        title: "Quota exhausted",
        subtitle: "Notify when no quota remains.",
        type: .quotaExhausted,
        threshold: 0
    ),
    AlertPreset(
        id: "daily_summary",
        title: "Daily summary",
        subtitle: "One summary notification every 24 hours.",
        type: .dailySummary,
        threshold: 0
    ),
    AlertPreset(
        id: "weekly_summary",
        title: "Weekly summary",
        subtitle: "One summary notification every 7 days.",
        type: .weeklySummary,
        threshold: 0
    ),
]
