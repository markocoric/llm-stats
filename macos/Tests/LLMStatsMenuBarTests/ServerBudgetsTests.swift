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

    func testServerBudgetAlertsAreReturnedAsIs() {
        let summary = Summary(
            generatedAt: "2026-12-31T09:00:00Z",
            totalsByCurrency: [:],
            hasWarnings: false,
            accounts: [account()],
            budgetAlerts: [serverAlert()]
        )

        XCTAssertEqual(BudgetChecker.checkBudgets(summary: summary), [serverAlert()])
    }

    func testEmptyServerBudgetAlertsStayEmptyWithoutLocalEvaluation() {
        let summary = Summary(
            generatedAt: "2026-12-31T09:00:00Z",
            totalsByCurrency: [:],
            hasWarnings: false,
            accounts: [account(remaining: 10)]
        )

        XCTAssertTrue(BudgetChecker.checkBudgets(summary: summary).isEmpty)
    }

    func testMissingBudgetAlertsDecodesAsEmpty() throws {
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
