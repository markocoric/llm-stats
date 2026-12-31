import Foundation

enum ExportFormat: String, Sendable {
    case json
    case csv
}

/// Portable snapshot matching the Android export document shape.
struct ExportDocument: Codable, Equatable, Sendable {
    let exportedAt: String
    let accounts: [ExportAccount]
    let alertRules: [AlertRule]
    let budgets: [Budget]

    enum CodingKeys: String, CodingKey {
        case exportedAt = "exported_at"
        case accounts
        case alertRules = "alert_rules"
        case budgets
    }
}

struct ExportAccount: Codable, Equatable, Sendable {
    let id: String
    let label: String
    let provider: String
    let enabled: Bool
    let latest: ExportSnapshot?
}

struct ExportSnapshot: Codable, Equatable, Sendable {
    let fetchedAt: String
    let status: String
    let unit: String
    let remaining: Double?
    let limitTotal: Double?
    let used: Double?

    enum CodingKeys: String, CodingKey {
        case fetchedAt = "fetched_at"
        case status
        case unit
        case remaining
        case limitTotal = "limit_total"
        case used
    }
}

/// Flattens the cached summary and local settings into an export document.
/// Kept pure so it can be tested without touching the network or disk.
func buildExportDocument(
    summary: Summary?,
    alertRules: [AlertRule],
    budgets: [Budget],
    exportedAt: String
) -> ExportDocument {
    ExportDocument(
        exportedAt: exportedAt,
        accounts: (summary?.accounts ?? []).map { account in
            ExportAccount(
                id: account.id,
                label: account.label,
                provider: account.provider,
                enabled: account.enabled,
                latest: account.latest.map { snapshot in
                    ExportSnapshot(
                        fetchedAt: snapshot.fetchedAt,
                        status: snapshot.status,
                        unit: snapshot.unit,
                        remaining: snapshot.remaining,
                        limitTotal: snapshot.limitTotal,
                        used: snapshot.used
                    )
                }
            )
        },
        alertRules: alertRules,
        budgets: budgets
    )
}

func encodeExportJSON(_ document: ExportDocument) -> Data {
    let encoder = JSONEncoder()
    encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
    return (try? encoder.encode(document)) ?? Data()
}

/// Sectioned CSV matching the Android fallback layout.
func encodeExportCSV(_ document: ExportDocument) -> Data {
    var out = ""

    out += "# Accounts\n"
    out += csvRow(["id", "label", "provider", "enabled"])
    for account in document.accounts {
        out += csvRow([
            account.id,
            account.label,
            account.provider,
            account.enabled ? "true" : "false",
        ])
    }

    out += "\n# Latest snapshots\n"
    out += csvRow([
        "account_id", "fetched_at", "status", "unit", "remaining", "limit_total", "used",
    ])
    for account in document.accounts {
        guard let snapshot = account.latest else { continue }
        let remaining = snapshot.remaining.map { String($0) } ?? ""
        let limitTotal = snapshot.limitTotal.map { String($0) } ?? ""
        let used = snapshot.used.map { String($0) } ?? ""
        out += csvRow([
            account.id,
            snapshot.fetchedAt,
            snapshot.status,
            snapshot.unit,
            remaining,
            limitTotal,
            used,
        ])
    }

    out += "\n# Alert rules\n"
    out += csvRow(["id", "account_id", "type", "threshold", "enabled", "last_triggered_at"])
    for rule in document.alertRules {
        let threshold = String(rule.threshold)
        let lastTriggered = rule.lastTriggeredAt.map { String($0) } ?? ""
        out += csvRow([
            rule.id,
            rule.accountID,
            rule.type.rawValue,
            threshold,
            rule.enabled ? "true" : "false",
            lastTriggered,
        ])
    }

    out += "\n# Budgets\n"
    out += csvRow(["id", "provider", "amount", "currency"])
    for budget in document.budgets {
        let amount = String(budget.amount)
        out += csvRow([
            budget.id,
            budget.provider,
            amount,
            budget.currency,
        ])
    }

    return Data(out.utf8)
}

private func csvRow(_ cells: [String]) -> String {
    cells.map(csvCell).joined(separator: ",") + "\n"
}

private func csvCell(_ value: String) -> String {
    let needsQuoting = value.contains { character in
        character == "," || character == "\"" || character == "\n" || character == "\r"
    }
    if needsQuoting {
        return "\"\(value.replacingOccurrences(of: "\"", with: "\"\""))\""
    }
    return value
}

/// Prefers a server-generated export and falls back to local generation when
/// the endpoint is missing (older server), the server is unreachable, or the
/// client is not configured.
struct ExportManager {
    typealias Downloader = (ExportFormat, URL, String) async -> Data?

    private let download: Downloader

    init(client: APIClient = APIClient()) {
        self.download = { format, baseURL, token in
            await client.downloadExport(
                format: format.rawValue,
                baseURL: baseURL,
                token: token
            )
        }
    }

    init(download: @escaping Downloader) {
        self.download = download
    }

    func export(
        format: ExportFormat,
        baseURL: URL?,
        token: String,
        summary: Summary?,
        alertRules: [AlertRule],
        budgets: [Budget],
        exportedAt: String = ISO8601DateFormatter().string(from: Date())
    ) async -> Data {
        if let baseURL, !token.isEmpty,
           let remote = await download(format, baseURL, token) {
            return remote
        }
        return localExport(
            format: format,
            summary: summary,
            alertRules: alertRules,
            budgets: budgets,
            exportedAt: exportedAt
        )
    }

    func localExport(
        format: ExportFormat,
        summary: Summary?,
        alertRules: [AlertRule],
        budgets: [Budget],
        exportedAt: String = ISO8601DateFormatter().string(from: Date())
    ) -> Data {
        let document = buildExportDocument(
            summary: summary,
            alertRules: alertRules,
            budgets: budgets,
            exportedAt: exportedAt
        )
        switch format {
        case .json:
            return encodeExportJSON(document)
        case .csv:
            return encodeExportCSV(document)
        }
    }
}
