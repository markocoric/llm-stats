import XCTest

@testable import LLMStatsMenuBar

final class MenuBarBadgeTests: XCTestCase {
    private let ollamaID = "ollama-personal"

    func testServerBadgeTextIsReturnedForEveryMode() {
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
                "server badge must be shown in \(mode.rawValue) mode"
            )
        }
    }

    func testMissingServerBadgeTextReturnsNil() {
        let summary = Summary(
            generatedAt: "2026-12-08T09:00:00Z",
            totalsByCurrency: ["USD": 7.56],
            hasWarnings: false,
            accounts: [],
            badgeText: nil
        )

        XCTAssertNil(badge(.total, summary: summary))
    }

    func testPinnedProviderUsesAccountProviderInAccountMode() {
        let summary = Summary(
            generatedAt: "2026-12-08T09:00:00Z",
            totalsByCurrency: [:],
            hasWarnings: false,
            accounts: [
                AccountSummary(
                    id: ollamaID,
                    label: "Ollama",
                    provider: "ollama",
                    enabled: true,
                    sortOrder: 0,
                    warnThreshold: nil,
                    isWarning: false,
                    latest: nil
                ),
            ]
        )

        XCTAssertEqual(
            MenuBarBadge.pinnedProvider(
                mode: .account,
                summary: summary,
                preferredProvider: "deepseek",
                preferredAccountID: ollamaID
            ),
            "ollama"
        )
        XCTAssertEqual(
            MenuBarBadge.pinnedProvider(
                mode: .total,
                summary: summary,
                preferredProvider: "deepseek",
                preferredAccountID: ollamaID
            ),
            "deepseek"
        )
    }

    private func badge(_ mode: MenuBarBadgeMode, summary: Summary) -> String? {
        MenuBarBadge.value(
            mode: mode,
            summary: summary,
            preferredProvider: "ollama",
            preferredAccountID: ollamaID
        )
    }
}
