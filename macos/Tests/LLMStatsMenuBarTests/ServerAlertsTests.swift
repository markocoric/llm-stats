import XCTest

@testable import LLMStatsMenuBar

final class ServerAlertsTests: XCTestCase {
    private let now: Int64 = 1_800_000_000_000

    private func account(remaining: Double = 20) -> AccountSummary {
        AccountSummary(
            id: "a",
            label: "Ollama",
            provider: "ollama",
            enabled: true,
            sortOrder: 0,
            warnThreshold: nil,
            isWarning: false,
            latest: Snapshot(
                fetchedAt: "2026-12-31T09:00:00Z",
                status: "ok",
                errorMessage: nil,
                unit: "PERCENT",
                remaining: remaining,
                limitTotal: 100,
                used: nil,
                secondaryBalance: nil,
                secondaryLabel: nil,
                resetAt: nil,
                usage24hUsd: nil,
                usage24hTokens: nil,
                windows: []
            )
        )
    }

    private func serverAlert() -> ActiveAlert {
        ActiveAlert(
            ruleID: "server-1",
            accountID: "a",
            ruleType: "percent_threshold",
            threshold: 25,
            currentValue: 20,
            message: "Quota at 20.0% (threshold: 25%)"
        )
    }

    private func localRule() -> AlertRule {
        AlertRule(
            id: "local-1",
            accountID: "a",
            type: .percentThreshold,
            threshold: 25,
            enabled: true
        )
    }

    func testServerAlertsTakePriorityOverLocalEvaluation() {
        let summary = Summary(
            generatedAt: "2026-12-31T09:00:00Z",
            totalsByCurrency: [:],
            hasWarnings: false,
            accounts: [account()],
            activeAlerts: [serverAlert()]
        )

        let evaluation = AlertEvaluator.evaluate(
            summary: summary,
            rules: [localRule()],
            now: now
        )

        XCTAssertEqual(evaluation.serverAlerts, [serverAlert()])
        XCTAssertTrue(evaluation.localAlerts.isEmpty)
    }

    func testMissingOrEmptyServerAlertsFallBackToLocalRules() {
        let summary = Summary(
            generatedAt: "2026-12-31T09:00:00Z",
            totalsByCurrency: [:],
            hasWarnings: false,
            accounts: [account()]
        )

        let evaluation = AlertEvaluator.evaluate(
            summary: summary,
            rules: [localRule()],
            now: now
        )

        XCTAssertTrue(evaluation.serverAlerts.isEmpty)
        XCTAssertEqual(evaluation.localAlerts.count, 1)
        XCTAssertEqual(evaluation.localAlerts.first?.rule.id, "local-1")
        XCTAssertEqual(evaluation.localAlerts.first?.rule.lastTriggeredAt, now)
    }

    func testLegacySummaryWithoutActiveAlertsDecodes() throws {
        let json = """
        {
          "generated_at": "2026-12-31T09:00:00Z",
          "totals_by_currency": {},
          "has_warnings": false,
          "accounts": []
        }
        """
        let summary = try JSONDecoder().decode(Summary.self, from: Data(json.utf8))
        XCTAssertTrue(summary.activeAlerts.isEmpty)
    }

    func testActiveAlertsDecodeFromSnakeCasePayload() throws {
        let json = """
        {
          "generated_at": "2026-12-31T09:00:00Z",
          "totals_by_currency": {},
          "has_warnings": false,
          "accounts": [],
          "active_alerts": [{
            "rule_id": "r1",
            "account_id": "a",
            "rule_type": "quota_exhausted",
            "threshold": 0,
            "current_value": 0,
            "message": "Quota exhausted"
          }]
        }
        """
        let summary = try JSONDecoder().decode(Summary.self, from: Data(json.utf8))
        XCTAssertEqual(summary.activeAlerts.count, 1)
        XCTAssertEqual(summary.activeAlerts.first?.ruleID, "r1")
        XCTAssertEqual(summary.activeAlerts.first?.ruleType, "quota_exhausted")
        XCTAssertEqual(summary.activeAlerts.first?.message, "Quota exhausted")
    }
}
