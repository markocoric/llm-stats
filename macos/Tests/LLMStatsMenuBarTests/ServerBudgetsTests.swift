import XCTest

@testable import LLMStatsMenuBar

final class ServerBudgetsTests: XCTestCase {
    private func account(remaining: Double = 40) -> AccountSummary {
        AccountSummary(
            id: "a",
            label: "Mistral",
            provider: "mistral",
            enabled: true,
            sortOrder: 0,
            warnThreshold: nil,
            isWarning: false,
            latest: Snapshot(
                fetchedAt: "2026-12-31T09:00:00Z",
                status: "ok",
                errorMessage: nil,
                unit: "USD",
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

    private func localBudget() -> Budget {
        Budget(
            id: "local-budget",
            provider: "mistral",
            amount: 50,
            currency: "USD"
        )
    }

    private func serverAlert() -> BudgetAlert {
        BudgetAlert(
            budgetID: "server-budget",
            provider: "mistral",
            amount: 50,
            spent: 60,
            currency: "USD",
            message: "mistral budget exceeded: 60.00 / 50.00 USD"
        )
    }

    func testServerBudgetAlertsTakePriorityOverLocalEvaluation() {
        let summary = Summary(
            generatedAt: "2026-12-31T09:00:00Z",
            totalsByCurrency: [:],
            hasWarnings: false,
            accounts: [account()],
            budgetAlerts: [serverAlert()]
        )

        let alerts = BudgetChecker.checkBudgets(summary: summary, budgets: [localBudget()])

        XCTAssertEqual(alerts, [serverAlert()])
    }

    func testMissingOrEmptyServerBudgetAlertsFallBackToLocalBudgets() {
        let summary = Summary(
            generatedAt: "2026-12-31T09:00:00Z",
            totalsByCurrency: [:],
            hasWarnings: false,
            accounts: [account()]
        )

        let alerts = BudgetChecker.checkBudgets(summary: summary, budgets: [localBudget()])

        XCTAssertEqual(alerts.count, 1)
        let alert = alerts[0]
        XCTAssertEqual(alert.budgetID, "local-budget")
        XCTAssertEqual(alert.provider, "mistral")
        XCTAssertEqual(alert.amount, 50)
        XCTAssertEqual(alert.spent, 60)
        XCTAssertEqual(alert.currency, "USD")
        XCTAssertTrue(alert.message.contains("mistral budget exceeded"))
    }

    func testLocalEvaluationSkipsLimitlessAccounts() {
        let payg = AccountSummary(
            id: "p",
            label: "DeepSeek",
            provider: "deepseek",
            enabled: true,
            sortOrder: 0,
            warnThreshold: nil,
            isWarning: false,
            latest: Snapshot(
                fetchedAt: "2026-12-31T09:00:00Z",
                status: "ok",
                errorMessage: nil,
                unit: "USD",
                remaining: 5,
                limitTotal: nil,
                used: nil,
                secondaryBalance: nil,
                secondaryLabel: nil,
                resetAt: nil,
                usage24hUsd: nil,
                usage24hTokens: nil,
                windows: []
            )
        )
        let summary = Summary(
            generatedAt: "2026-12-31T09:00:00Z",
            totalsByCurrency: [:],
            hasWarnings: false,
            accounts: [payg]
        )
        let budget = Budget(id: "b", provider: "deepseek", amount: 1, currency: "USD")

        XCTAssertTrue(
            BudgetChecker.checkBudgets(summary: summary, budgets: [budget]).isEmpty
        )
    }

    func testLegacySummaryWithoutBudgetAlertsDecodes() throws {
        let json = """
        {
          "generated_at": "2026-12-31T09:00:00Z",
          "totals_by_currency": {},
          "has_warnings": false,
          "accounts": []
        }
        """
        let summary = try JSONDecoder().decode(Summary.self, from: Data(json.utf8))
        XCTAssertTrue(summary.budgetAlerts.isEmpty)
    }

    func testBudgetAlertsDecodeFromSnakeCasePayload() throws {
        let json = """
        {
          "generated_at": "2026-12-31T09:00:00Z",
          "totals_by_currency": {},
          "has_warnings": false,
          "accounts": [],
          "budget_alerts": [{
            "budget_id": "b1",
            "provider": "mistral",
            "amount": 50,
            "spent": 60,
            "currency": "USD",
            "message": "mistral budget exceeded: 60.00 / 50.00 USD"
          }]
        }
        """
        let summary = try JSONDecoder().decode(Summary.self, from: Data(json.utf8))
        XCTAssertEqual(summary.budgetAlerts.count, 1)
        XCTAssertEqual(summary.budgetAlerts.first?.budgetID, "b1")
        XCTAssertEqual(summary.budgetAlerts.first?.provider, "mistral")
        XCTAssertEqual(summary.budgetAlerts.first?.amount, 50)
        XCTAssertEqual(summary.budgetAlerts.first?.spent, 60)
    }
}
