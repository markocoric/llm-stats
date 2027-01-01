import AppKit
import SwiftUI

struct MenuBarView: View {
    @Bindable var model: StatusViewModel
    let onOpenSettings: () -> Void
    let onClose: () -> Void

    var body: some View {
        Group {
            if let version = model.serverUpdateRequired {
                serverUpdateView(version)
            } else {
                VStack(spacing: 0) {
                    header
                    Divider()
                    if let error = model.lastError {
                        errorBanner(error)
                    }
                    content
                    Divider()
                    footer
                }
            }
        }
        .frame(width: 360)
        .focusEffectDisabled()
    }

    private func serverUpdateView(_ version: String) -> some View {
        VStack(spacing: 12) {
            Image(systemName: "exclamationmark.triangle.fill")
                .font(.system(size: 22))
                .foregroundStyle(.orange)
            Text("Server update required")
                .font(.headline)
            Text(
                "Your server is running version \(version), but this app requires " +
                    "version \(ServerVersion.required) or higher.\n\n" +
                    "Please update your server and try again."
            )
            .font(.caption)
            .foregroundStyle(.secondary)
            .multilineTextAlignment(.center)
            Button("OK") {
                NSApplication.shared.terminate(nil)
            }
            .buttonStyle(.borderedProminent)
            .menuBarControl()
        }
        .padding(24)
        .frame(maxWidth: .infinity)
    }

    // MARK: Header

    private var header: some View {
        HStack(spacing: 8) {
            Image(systemName: "chart.bar.fill")
                .font(.system(size: 14, weight: .semibold))
                .foregroundStyle(Color.accentColor)

            VStack(alignment: .leading, spacing: 1) {
                Text("LLM Stats")
                    .font(.system(size: 13, weight: .semibold))
                TimelineView(.periodic(from: .now, by: 30)) { context in
                    Text(updatedText(now: context.date))
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                }
            }

            Spacer(minLength: 0)

            if model.isRefreshing {
                ProgressView()
                    .controlSize(.mini)
            } else {
                Button {
                    Task { await model.refreshAll() }
                } label: {
                    Image(systemName: "arrow.clockwise")
                }
                .buttonStyle(.borderless)
                .help("Refresh all subscriptions")
                .disabled(!model.canRefresh)
                .menuBarControl()
            }

            Button {
                onOpenSettings()
            } label: {
                Image(systemName: "gearshape")
            }
            .buttonStyle(.borderless)
            .help("Settings")
            .menuBarControl()

            Button {
                onClose()
            } label: {
                Image(systemName: "xmark")
            }
            .buttonStyle(.borderless)
            .help("Close")
            .menuBarControl()
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 9)
    }

    private func updatedText(now: Date) -> String {
        guard let summary = model.summary else {
            return model.isConfigured ? "Waiting for the first snapshot…" : "Not configured"
        }
        let base = "Updated \(Format.relative(summary.generatedAt, now: now))"
        return model.lastError == nil ? base : "\(base) · offline"
    }

    private func errorBanner(_ message: String) -> some View {
        HStack(alignment: .top, spacing: 8) {
            Image(systemName: "exclamationmark.triangle.fill")
                .foregroundStyle(.orange)
                .font(.caption)
            Text(message)
                .font(.caption)
                .fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
            Button("Retry") {
                Task { await model.fetchSummary(showSpinner: true) }
            }
            .buttonStyle(.borderless)
            .font(.caption.weight(.semibold))
            .disabled(!model.canRefresh)
            .menuBarControl()
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 8)
        .background(Color.orange.opacity(0.12))
    }

    // MARK: Content

    @ViewBuilder
    private var content: some View {
        if !model.isConfigured {
            setupView
        } else if let summary = model.summary {
            if summary.accounts.isEmpty {
                emptyView
            } else {
                summaryContent
            }
        } else if model.isFetching {
            ProgressView("Loading…")
                .controlSize(.small)
                .frame(maxWidth: .infinity)
                .padding(.vertical, 32)
        } else {
            noDataView
        }
    }

    private var summaryContent: some View {
        let groups = model.providerGroups

        return TimelineView(.periodic(from: .now, by: 30)) { context in
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    totalsRow
                    if groups.isEmpty {
                        Text("No subscriptions in the current summary.")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .padding(.vertical, 8)
                    } else {
                        ForEach(groups) { group in
                            providerSection(group, now: context.date)
                        }
                    }
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 12)
            }
            .frame(minHeight: 150, maxHeight: 430)
            .opacity(model.lastError == nil ? 1 : 0.72)
        }
    }

    @ViewBuilder
    private var totalsRow: some View {
        let entries = (model.summary?.totalsByCurrency ?? [:])
            .map { TotalEntry(id: $0.key, value: $0.value) }
            .sorted { $0.id < $1.id }

        HStack(spacing: 6) {
            if entries.isEmpty {
                Text("No balances yet")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            } else {
                ForEach(entries) { entry in
                    totalChip(unit: entry.id, value: entry.value)
                }
            }
            Spacer(minLength: 0)
        }
    }

    private func totalChip(unit: String, value: Double) -> some View {
        HStack(spacing: 4) {
            Text(unit)
                .font(.system(size: 9, weight: .bold))
                .foregroundStyle(.secondary)
            Text(Format.value(value, unit: unit))
                .font(.caption.weight(.semibold))
                .monospacedDigit()
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 4)
        .background(Color.primary.opacity(0.06), in: Capsule())
    }

    private func providerSection(_ group: ProviderGroup, now: Date) -> some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: 6) {
                ProviderIconView(
                    provider: group.id,
                    color: providerColor(group.id),
                    size: 14
                )
                Text(group.title)
                    .font(.caption.weight(.semibold))
                Text("\(group.accounts.count)")
                    .font(.caption2)
                    .foregroundStyle(.secondary)
                if model.pinnedProvider == group.id {
                    Image(systemName: "pin.fill")
                        .font(.system(size: 8))
                        .foregroundStyle(.tertiary)
                        .help("Menu bar default")
                }
            }

            VStack(spacing: 0) {
                ForEach(group.accounts) { account in
                    accountRow(account, now: now)
                    if account.id != group.accounts.last?.id {
                        Divider().padding(.leading, 12)
                    }
                }
            }
            .background(Color.primary.opacity(0.045), in: RoundedRectangle(cornerRadius: 10))
            .overlay(
                RoundedRectangle(cornerRadius: 10)
                    .stroke(Color.primary.opacity(0.06), lineWidth: 1)
            )
        }
    }

    private func accountRow(_ account: AccountSummary, now: Date) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 6) {
                Text(account.label)
                    .font(.system(size: 13, weight: .semibold))
                    .lineLimit(1)
                    .truncationMode(.tail)

                if model.menuBarBadgeMode == .account &&
                    model.preferredAccountID == account.id {
                    Image(systemName: "pin.fill")
                        .font(.system(size: 8))
                        .foregroundStyle(.tertiary)
                        .help("Menu bar default")
                }

                statusBadge(account)

                Spacer(minLength: 0)

                Button {
                    Task { await model.refreshAccount(account) }
                } label: {
                    Image(systemName: "arrow.clockwise")
                        .font(.caption)
                }
                .buttonStyle(.borderless)
                .help("Refresh \(account.label)")
                .disabled(!model.canRefresh || !account.enabled)
                .menuBarControl()
            }

            if let latest = account.latest {
                if latest.isOK {
                    metricView(account: account, latest: latest, now: now)
                } else {
                    errorRow(latest)
                }
            } else {
                Text(account.enabled ? "No snapshot yet" : "Paused")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 9)
        .background(
            account.isWarning ? Color.orange.opacity(0.08) : Color.clear,
            in: RoundedRectangle(cornerRadius: 8)
        )
    }

    private func metricView(account: AccountSummary, latest: Snapshot, now: Date) -> some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                Text(Format.value(latest.remaining, unit: latest.unit))
                    .font(.system(size: 20, weight: .bold, design: .rounded))
                    .monospacedDigit()
                Text(primaryCaption(latest, provider: account.provider))
                    .font(.caption2)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }

            if let ratio = remainingRatio(
                limit: latest.limitTotal,
                used: latest.used,
                remaining: latest.remaining
            ) {
                ProgressView(value: ratio)
                    .progressViewStyle(.linear)
                    .tint(providerColor(account.provider))
            }

            ForEach(latest.windows) { window in
                windowRow(window, provider: account.provider, now: now)
            }

            if let resetAt = latest.resetAt {
                Label(Format.reset(resetAt, now: now), systemImage: "clock")
                    .font(.caption2)
                    .foregroundStyle(.secondary)
            }

            HStack(spacing: 8) {
                if let secondary = latest.secondaryBalance {
                    Text(Format.secondary(secondary, label: latest.secondaryLabel, unit: latest.unit))
                }
                if let usage = latest.usage24hUsd {
                    Text("24h \(Format.value(usage, unit: "USD"))")
                }
                if let tokens = latest.usage24hTokens {
                    Text("\(Format.compactTokens(tokens)) tokens")
                }
            }
            .font(.caption2)
            .foregroundStyle(.secondary)

            if let subject = account.warningSubject, let threshold = account.warnThreshold {
                Text("\(subject) (\(Format.value(threshold, unit: latest.unit))).")
                    .font(.caption2)
                    .foregroundStyle(.orange)
            }
        }
    }

    private func windowRow(_ window: QuotaWindow, provider: String, now: Date) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            HStack(spacing: 6) {
                Text(window.label)
                    .font(.caption2.weight(.semibold))
                    .foregroundStyle(.secondary)
                Text("\(Format.value(window.remaining, unit: window.unit)) left")
                    .font(.caption2)
                    .foregroundStyle(.secondary)
                if window.unit == "TOKENS", let limit = window.limitTotal, let used = window.used {
                    Text("(\(Format.compact(used)) / \(Format.compact(limit)))")
                        .font(.caption2)
                        .foregroundStyle(.tertiary)
                }
                Spacer(minLength: 0)
                if let resetAt = window.resetAt {
                    Text(Format.reset(resetAt, now: now))
                        .font(.caption2)
                        .foregroundStyle(.tertiary)
                }
            }

            if window.unit != "TOKENS",
                let ratio = remainingRatio(
                    limit: window.limitTotal,
                    used: window.used,
                    remaining: window.remaining
                )
            {
                ProgressView(value: ratio)
                    .progressViewStyle(.linear)
                    .tint(providerColor(provider).opacity(0.75))
                    .controlSize(.mini)
            }
        }
    }

    private func errorRow(_ latest: Snapshot) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(latest.errorMessage ?? "The provider call failed.")
                .font(.caption)
                .foregroundStyle(.red)
                .fixedSize(horizontal: false, vertical: true)
            Text("Last attempt \(Format.relative(latest.fetchedAt))")
                .font(.caption2)
                .foregroundStyle(.secondary)
        }
    }

    private func primaryCaption(_ latest: Snapshot, provider: String) -> String {
        guard latest.remaining != nil else { return "no balance" }
        switch latest.unit {
        case "PERCENT":
            // Ollama legacy plans expose a 5-hour session as the primary
            // metric plus a weekly window. Naming the primary keeps the
            // headline from looking like the whole plan's balance.
            if provider == "ollama", !latest.windows.isEmpty {
                return "5h session remaining"
            }
            return "remaining quota"
        case "USD", "CNY":
            if let limit = latest.limitTotal {
                return "of \(Format.value(limit, unit: latest.unit))"
            }
            return "prepaid"
        default:
            return "credits"
        }
    }

    private func remainingRatio(limit: Double?, used: Double?, remaining: Double?) -> Double? {
        guard let limit, limit.isFinite, limit > 0 else { return nil }

        let remainingValue: Double?
        if let remaining, remaining.isFinite {
            remainingValue = remaining
        } else if let used, used.isFinite {
            remainingValue = limit - used
        } else {
            remainingValue = nil
        }

        guard let remainingValue else { return nil }
        return min(max(remainingValue / limit, 0), 1)
    }

    @ViewBuilder
    private func statusBadge(_ account: AccountSummary) -> some View {
        if !account.enabled {
            pill("Paused", color: .secondary)
        } else if account.hasError {
            pill("Error", color: .red)
        } else if account.isWarning {
            pill("Low", color: .orange)
        } else if account.latest != nil {
            pill("OK", color: .green)
        } else {
            pill("No data", color: .secondary)
        }
    }

    private func pill(_ text: String, color: Color) -> some View {
        Text(text.uppercased())
            .font(.system(size: 8.5, weight: .bold))
            .tracking(0.4)
            .padding(.horizontal, 5)
            .padding(.vertical, 2)
            .foregroundStyle(color)
            .background(color.opacity(0.14), in: Capsule())
    }

    // MARK: Empty / setup

    private var setupView: some View {
        VStack(spacing: 9) {
            Image(systemName: "key.horizontal")
                .font(.system(size: 22))
                .foregroundStyle(.secondary)
            Text("Connect to your server")
                .font(.headline)
            Text("Set the server URL and client API token in Settings to start tracking balances.")
                .font(.caption)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
            Button {
                onOpenSettings()
            } label: {
                Text("Open Settings")
            }
            .buttonStyle(.borderedProminent)
            .menuBarControl()
        }
        .padding(24)
        .frame(maxWidth: .infinity)
    }

    private var emptyView: some View {
        VStack(spacing: 9) {
            Image(systemName: "tray")
                .font(.system(size: 22))
                .foregroundStyle(.secondary)
            Text("No subscriptions yet")
                .font(.headline)
            Text("Add Ollama, DeepSeek or QwenCloud accounts in the web dashboard.")
                .font(.caption)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
            Button("Open Dashboard") {
                model.openDashboard()
            }
            .buttonStyle(.bordered)
            .menuBarControl()
        }
        .padding(24)
        .frame(maxWidth: .infinity)
    }

    private var noDataView: some View {
        VStack(spacing: 9) {
            Image(systemName: "wifi.exclamationmark")
                .font(.system(size: 22))
                .foregroundStyle(.secondary)
            Text("No data yet")
                .font(.headline)
            Text("The server has not returned a snapshot for this configuration.")
                .font(.caption)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
            Button("Try Again") {
                Task { await model.fetchSummary(showSpinner: true) }
            }
            .buttonStyle(.bordered)
            .disabled(!model.canRefresh)
            .menuBarControl()
        }
        .padding(24)
        .frame(maxWidth: .infinity)
    }

    // MARK: Footer

    private var footer: some View {
        HStack(spacing: 7) {
            Circle()
                .fill(connectionColor)
                .frame(width: 6, height: 6)
            Text(model.connectionLabel)
                .font(.caption2)
                .foregroundStyle(.secondary)
                .lineLimit(1)

            Spacer(minLength: 0)

            Button("Dashboard") {
                model.openDashboard()
            }
            .buttonStyle(.borderless)
            .font(.caption2)
            .menuBarControl()

            Button("Quit") {
                NSApplication.shared.terminate(nil)
            }
            .buttonStyle(.borderless)
            .font(.caption2)
            .menuBarControl()
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 7)
    }

    private var connectionColor: Color {
        if !model.isConfigured { return .secondary }
        if model.lastError != nil { return .orange }
        return .green
    }

    private func providerColor(_ provider: String) -> Color {
        switch provider {
        case "ollama":
            return .orange
        case "deepseek":
            return .blue
        case "qwen_token_plan":
            return .purple
        case "kimi":
            return .indigo
        case "mimo":
            return .teal
        case "minimax":
            return .pink
        case "zai":
            return Color(red: 0x16 / 255.0, green: 0xA3 / 255.0, blue: 0x4A / 255.0)
        case "kimi_coding":
            return Color(red: 0x4F / 255.0, green: 0x46 / 255.0, blue: 0xE5 / 255.0)
        case "opencode_go":
            return Color(red: 0xF4 / 255.0, green: 0x3F / 255.0, blue: 0x5E / 255.0)
        case "mistral":
            return Color(red: 0xFF / 255.0, green: 0x82 / 255.0, blue: 0x05 / 255.0)
        case "openai_codex":
            return Color(red: 0x10 / 255.0, green: 0xA3 / 255.0, blue: 0x7F / 255.0)
        case "openrouter":
            return Color(red: 0x7C / 255.0, green: 0x3A / 255.0, blue: 0xED / 255.0)
        case "openai":
            return Color(red: 0x05 / 255.0, green: 0x96 / 255.0, blue: 0x69 / 255.0)
        case "antigravity":
            return Color(red: 0x25 / 255.0, green: 0x63 / 255.0, blue: 0xEB / 255.0)
        case "siliconflow":
            return Color(red: 0x8B / 255.0, green: 0x5C / 255.0, blue: 0xF6 / 255.0)
        case "xai":
            return Color(red: 0x94 / 255.0, green: 0xA3 / 255.0, blue: 0xB8 / 255.0)
        case "anthropic":
            return Color(red: 0xD9 / 255.0, green: 0x77 / 255.0, blue: 0x57 / 255.0)
        default:
            return .gray
        }
    }
}

private struct TotalEntry: Identifiable {
    let id: String
    let value: Double
}

private extension View {
    /// Menu bar actions stay mouse/keyboard-activatable but do not take Tab
    /// focus or draw a focus ring.
    func menuBarControl() -> some View {
        focusable(false).focusEffectDisabled()
    }
}
