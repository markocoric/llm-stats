import XCTest

@testable import LLMStatsMenuBar

final class MenuBarBadgeTests: XCTestCase {
    private let ollamaID = "ollama-personal"

    // MARK: - Server badge

    func testServerBadgeTextTakesPrecedenceOverLocalCalculation() {
        let summary = Summary(
            generatedAt: "2026-12-08T09:00:00Z",
            totalsByCurrency: ["USD": 7.56],
            hasWarnings: false,
            accounts: [],
            badgeText: "O 83%"
        )

        for mode in MenuBarBadgeMode.allCases {
            XCTAssertEqual(
                badge(mode, summary: summary),
                "O 83%",
                "server badge must win in \(mode.rawValue) mode"
            )
        }
    }

    func testMissingServerBadgeTextFallsBackToLocalCalculation() {
        let summary = Summary(
            generatedAt: "2026-12-08T09:00:00Z",
            totalsByCurrency: ["USD": 7.56],
            hasWarnings: false,
            accounts: [],
            badgeText: nil
        )

        XCTAssertEqual(badge(.total, summary: summary), "7.56 USD")
    }

    // MARK: - Account mode

    func testAccountBadgeShowsSessionAndWeeklyWindows() {
        // Session still looks healthy at 98.22%, but the 7-day window is the
        // binding limit at 74.89%. The badge shows both, session first.
        let summary = Summary(
            generatedAt: "2026-12-08T09:00:00Z",
            totalsByCurrency: [:],
            hasWarnings: false,
            accounts: [
                account(
                    id: ollamaID,
                    provider: "ollama",
                    latest: percentSnapshot(
                        primary: 98.22,
                        windows: [
                            window("Session", 98.22),
                            window("Weekly", 74.89),
                        ]
                    )
                )
            ]
        )

        XCTAssertEqual(badge(.account, summary: summary), "O 98% · 75%")
    }

    func testAccountBadgeShowsWeeklyWindowFromApiShape() {
        // The API removes the window that became the primary metric, so a real
        // payload carries only Weekly alongside the session value.
        let summary = Summary(
            generatedAt: "2026-12-08T09:00:00Z",
            totalsByCurrency: [:],
            hasWarnings: false,
            accounts: [
                account(
                    id: ollamaID,
                    provider: "ollama",
                    latest: percentSnapshot(
                        primary: 98.22,
                        resetAt: "2026-12-08T15:00:00Z",
                        windows: [
                            window("Weekly", 74.89, resetAt: "2026-12-14T00:00:00Z")
                        ]
                    )
                )
            ]
        )

        XCTAssertEqual(badge(.account, summary: summary), "O 98% · 75%")
    }

    func testAccountBadgeKeepsBothWindowsWhenSessionIsTighter() {
        let summary = Summary(
            generatedAt: "2026-12-08T09:00:00Z",
            totalsByCurrency: [:],
            hasWarnings: false,
            accounts: [
                account(
                    id: ollamaID,
                    provider: "ollama",
                    latest: percentSnapshot(
                        primary: 12.0,
                        resetAt: "2026-12-08T15:00:00Z",
                        windows: [window("Weekly", 64.0, resetAt: "2026-12-14T00:00:00Z")]
                    )
                )
            ]
        )

        XCTAssertEqual(badge(.account, summary: summary), "O 12% · 64%")
    }

    func testAccountBadgeShowsSingleValueWithoutExtraWindows() {
        let summary = Summary(
            generatedAt: "2026-12-08T09:00:00Z",
            totalsByCurrency: [:],
            hasWarnings: false,
            accounts: [
                account(
                    id: ollamaID,
                    provider: "ollama",
                    latest: percentSnapshot(primary: 88.0)
                )
            ]
        )

        XCTAssertEqual(badge(.account, summary: summary), "O 88%")
    }

    func testAccountBadgeIgnoresWindowsWithOtherUnits() {
        let summary = Summary(
            generatedAt: "2026-12-08T09:00:00Z",
            totalsByCurrency: [:],
            hasWarnings: false,
            accounts: [
                account(
                    id: ollamaID,
                    provider: "ollama",
                    latest: percentSnapshot(
                        primary: 88.0,
                        windows: [window("Weekly", 4.0, unit: "TOKENS")]
                    )
                )
            ]
        )

        XCTAssertEqual(badge(.account, summary: summary), "O 88%")
    }

    func testAccountBadgeKeepsCurrencyValue() {
        let summary = Summary(
            generatedAt: "2026-12-08T09:00:00Z",
            totalsByCurrency: ["USD": 7.56],
            hasWarnings: false,
            accounts: [
                account(
                    id: ollamaID,
                    provider: "deepseek",
                    latest: Snapshot(
                        fetchedAt: "2026-12-08T09:00:00Z",
                        status: "ok",
                        errorMessage: nil,
                        unit: "USD",
                        remaining: 7.56,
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
            ]
        )

        XCTAssertEqual(badge(.account, summary: summary), "DS 7.56 USD")
    }

    func testAccountBadgeUsesKimiCodeAndCurrency() {
        let summary = Summary(
            generatedAt: "2026-12-08T09:00:00Z",
            totalsByCurrency: ["USD": 49.59],
            hasWarnings: false,
            accounts: [
                account(
                    id: ollamaID,
                    provider: "kimi",
                    latest: Snapshot(
                        fetchedAt: "2026-12-08T09:00:00Z",
                        status: "ok",
                        errorMessage: nil,
                        unit: "USD",
                        remaining: 49.58894,
                        limitTotal: nil,
                        used: nil,
                        secondaryBalance: 46.58893,
                        secondaryLabel: "voucher_balance",
                        resetAt: nil,
                        usage24hUsd: nil,
                        usage24hTokens: nil,
                        windows: []
                    )
                )
            ]
        )

        XCTAssertEqual(badge(.account, summary: summary), "K 49.6 USD")
        // The badge is locale-independent; the expanded list stays localized.
        XCTAssertEqual(
            Format.compactCurrency(49.58894, code: "USD"),
            "49.6 USD"
        )
        XCTAssertTrue(
            Format.secondary(46.58893, label: "voucher_balance", unit: "USD")
                .hasSuffix(" vouchers")
        )
        XCTAssertEqual(ProviderCatalog.title(for: "kimi"), "Kimi")
    }

    func testAccountBadgeUsesMiMoCodeAndCurrency() {
        let summary = Summary(
            generatedAt: "2026-12-08T09:00:00Z",
            totalsByCurrency: ["CNY": 15.0],
            hasWarnings: false,
            accounts: [
                account(
                    id: ollamaID,
                    provider: "mimo",
                    latest: Snapshot(
                        fetchedAt: "2026-12-08T09:00:00Z",
                        status: "ok",
                        errorMessage: nil,
                        unit: "CNY",
                        remaining: 15.0,
                        limitTotal: nil,
                        used: nil,
                        secondaryBalance: 2.5,
                        secondaryLabel: "gift_balance",
                        resetAt: nil,
                        usage24hUsd: nil,
                        usage24hTokens: nil,
                        windows: []
                    )
                )
            ]
        )

        XCTAssertEqual(badge(.account, summary: summary), "M 15.0 CNY")
        XCTAssertTrue(
            Format.secondary(2.5, label: "gift_balance", unit: "CNY").hasSuffix(" gift")
        )
        XCTAssertEqual(ProviderCatalog.title(for: "mimo"), "Xiaomi MiMo")
    }

    func testAccountBadgeShowsMiniMaxSessionAndWeeklyPair() {
        // MiniMax Token Plan uses the same 5h + weekly shape as Ollama, so the
        // badge must show both windows instead of only the tightest one.
        let summary = Summary(
            generatedAt: "2026-12-08T09:00:00Z",
            totalsByCurrency: [:],
            hasWarnings: true,
            accounts: [
                account(
                    id: ollamaID,
                    provider: "minimax",
                    latest: percentSnapshot(
                        primary: 6.5,
                        resetAt: "2026-12-08T21:00:00Z",
                        windows: [window("Weekly", 77.5, resetAt: "2026-12-14T00:00:00Z")]
                    )
                )
            ]
        )

        XCTAssertEqual(badge(.account, summary: summary), "MM 7% · 78%")
    }

    // MARK: - Provider mode

    func testProviderBadgeUsesLowestWindowAcrossAccounts() {
        let summary = Summary(
            generatedAt: "2026-12-08T09:00:00Z",
            totalsByCurrency: [:],
            hasWarnings: false,
            accounts: [
                account(
                    id: "a",
                    provider: "ollama",
                    latest: percentSnapshot(
                        primary: 98.22,
                        windows: [
                            window("Session", 98.22),
                            window("Weekly", 74.89),
                        ]
                    )
                ),
                account(
                    id: "b",
                    provider: "ollama",
                    latest: percentSnapshot(
                        primary: 40.0,
                        windows: [window("Weekly", 60.0)]
                    )
                ),
            ]
        )

        XCTAssertEqual(badge(.preferredProvider, summary: summary), "O 40%")
    }

    // MARK: - Lowest percent mode

    func testLowestPercentModeIncludesWeeklyWindow() {
        let summary = Summary(
            generatedAt: "2026-12-08T09:00:00Z",
            totalsByCurrency: [:],
            hasWarnings: false,
            accounts: [
                account(
                    id: "a",
                    provider: "ollama",
                    latest: percentSnapshot(
                        primary: 98.22,
                        windows: [
                            window("Session", 98.22),
                            window("Weekly", 74.89),
                        ]
                    )
                ),
                account(
                    id: "b",
                    provider: "qwen_token_plan",
                    latest: percentSnapshot(primary: 80.0)
                ),
            ]
        )

        XCTAssertEqual(badge(.lowestPercent, summary: summary), "75%")
    }

    // MARK: - Helpers

    private func badge(_ mode: MenuBarBadgeMode, summary: Summary) -> String? {
        MenuBarBadge.value(
            mode: mode,
            summary: summary,
            preferredProvider: "ollama",
            preferredAccountID: ollamaID
        )
    }

    private func account(id: String, provider: String, latest: Snapshot) -> AccountSummary {
        AccountSummary(
            id: id,
            label: id,
            provider: provider,
            enabled: true,
            sortOrder: 0,
            warnThreshold: nil,
            isWarning: false,
            latest: latest
        )
    }

    private func percentSnapshot(
        primary: Double,
        resetAt: String? = nil,
        windows: [QuotaWindow] = []
    ) -> Snapshot {
        Snapshot(
            fetchedAt: "2026-12-08T09:00:00Z",
            status: "ok",
            errorMessage: nil,
            unit: "PERCENT",
            remaining: primary,
            limitTotal: nil,
            used: nil,
            secondaryBalance: nil,
            secondaryLabel: nil,
            resetAt: resetAt,
            usage24hUsd: nil,
            usage24hTokens: nil,
            windows: windows
        )
    }

    private func window(
        _ label: String,
        _ remaining: Double,
        unit: String = "PERCENT",
        resetAt: String? = nil
    ) -> QuotaWindow {
        QuotaWindow(
            label: label,
            unit: unit,
            remaining: remaining,
            limitTotal: nil,
            used: nil,
            resetAt: resetAt
        )
    }
}