import XCTest

@testable import LLMStatsMenuBar

final class SmartAlertsTests: XCTestCase {
    private let now: Int64 = 1_800_000_000_000
    private var day: Int64 { AlertEvaluator.dayMillis }
    private var week: Int64 { AlertEvaluator.weekMillis }

    private func account(
        id: String = "a",
        remaining: Double? = 50,
        limit: Double? = 100,
        unit: String = "PERCENT",
        status: String = "ok",
        enabled: Bool = true
    ) -> AccountSummary {
        AccountSummary(
            id: id,
            label: id,
            provider: "ollama",
            enabled: enabled,
            sortOrder: 0,
            warnThreshold: nil,
            isWarning: false,
            latest: Snapshot(
                fetchedAt: "2026-12-09T09:00:00Z",
                status: status,
                errorMessage: nil,
                unit: unit,
                remaining: remaining,
                limitTotal: limit,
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

    private func rule(
        id: String = "r",
        accountID: String = "a",
        type: AlertType = .percentThreshold,
        threshold: Double = 25,
        enabled: Bool = true,
        lastTriggeredAt: Int64? = nil
    ) -> AlertRule {
        AlertRule(
            id: id,
            accountID: accountID,
            type: type,
            threshold: threshold,
            enabled: enabled,
            lastTriggeredAt: lastTriggeredAt
        )
    }

    private func summary(_ accounts: [AccountSummary]) -> Summary {
        Summary(
            generatedAt: "2026-12-09T09:00:00Z",
            totalsByCurrency: [:],
            hasWarnings: false,
            accounts: accounts
        )
    }

    private func triggered(
        _ accounts: [AccountSummary],
        rules: [AlertRule]
    ) -> [TriggeredAlert] {
        AlertEvaluator.triggeredAlerts(summary: summary(accounts), rules: rules, now: now)
    }

    func testPercentThresholdFiresAtOrBelowThreshold() {
        XCTAssertEqual(
            triggered([account(remaining: 24)], rules: [rule(threshold: 25)]).count,
            1
        )
        XCTAssertEqual(
            triggered([account(remaining: 25)], rules: [rule(threshold: 25)]).count,
            1
        )
        XCTAssertTrue(
            triggered([account(remaining: 26)], rules: [rule(threshold: 25)]).isEmpty
        )
    }

    func testPercentThresholdRespectsCooldown() {
        let accounts = [account(remaining: 5)]

        XCTAssertTrue(
            triggered(accounts, rules: [
                rule(threshold: 25, lastTriggeredAt: now - day + 1)
            ]).isEmpty
        )
        XCTAssertEqual(
            triggered(accounts, rules: [
                rule(threshold: 25, lastTriggeredAt: now - day)
            ]).count,
            1
        )
    }

    func testMultiplePercentPresetsFireIndependently() {
        let accounts = [account(remaining: 4)]
        let rules = [
            rule(id: "25", threshold: 25),
            rule(id: "10", threshold: 10),
            rule(id: "5", threshold: 5),
        ]

        XCTAssertEqual(triggered(accounts, rules: rules).map { $0.rule.id }, ["25", "10", "5"])
    }

    func testExhaustedRuleRequiresZeroOrLess() {
        let rules = [rule(type: .quotaExhausted, threshold: 0)]

        XCTAssertTrue(triggered([account(remaining: 1)], rules: rules).isEmpty)
        XCTAssertEqual(triggered([account(remaining: 0)], rules: rules).count, 1)
    }

    func testSummaryRulesUseTheirOwnIntervals() {
        let accounts = [account(remaining: 80)]
        let daily = rule(type: .dailySummary, threshold: 0)
        let weekly = rule(type: .weeklySummary, threshold: 0)

        XCTAssertEqual(triggered(accounts, rules: [daily, weekly]).count, 2)
        XCTAssertTrue(
            triggered(accounts, rules: [
                rule(type: .dailySummary, threshold: 0, lastTriggeredAt: now - day + 1)
            ]).isEmpty
        )
        XCTAssertTrue(
            triggered(accounts, rules: [
                rule(type: .weeklySummary, threshold: 0, lastTriggeredAt: now - week + 1)
            ]).isEmpty
        )
        XCTAssertEqual(
            triggered(accounts, rules: [
                rule(type: .dailySummary, threshold: 0, lastTriggeredAt: now - day)
            ]).count,
            1
        )
        XCTAssertEqual(
            triggered(accounts, rules: [
                rule(type: .weeklySummary, threshold: 0, lastTriggeredAt: now - week)
            ]).count,
            1
        )
    }

    func testDisabledRulesAccountsAndErrorSnapshotsAreSkipped() {
        XCTAssertTrue(
            triggered([account(status: "error")], rules: [rule(threshold: 100)]).isEmpty
        )
        XCTAssertTrue(
            triggered([account(remaining: 0, enabled: false)], rules: [rule(threshold: 100)])
                .isEmpty
        )
        XCTAssertTrue(
            triggered([account(remaining: 0)], rules: [rule(threshold: 100, enabled: false)])
                .isEmpty
        )
    }

    func testNonPositiveOrMissingLimitDoesNotTriggerPercentRules() {
        let rules = [rule(threshold: 25)]

        XCTAssertTrue(triggered([account(remaining: 5, limit: nil)], rules: rules).isEmpty)
        XCTAssertTrue(triggered([account(remaining: 5, limit: 0)], rules: rules).isEmpty)
    }

    func testTriggeredRuleCarriesNewLastTriggeredTimestamp() {
        let result = triggered([account(remaining: 5)], rules: [rule(threshold: 25)])

        XCTAssertEqual(result.first?.rule.lastTriggeredAt, now)
    }
}
