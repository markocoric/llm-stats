import XCTest

@testable import LLMStatsMenuBar

/// Runs the cross-platform badge vectors in `tests/badge-cases.json`.
///
/// This is the parity contract between the menu bar and the Android app: both
/// suites read the same file and must produce the same strings. The file is
/// resolved relative to this source file so the test fails loudly (rather than
/// skipping silently) when it moves or disappears.
final class BadgeVectorsTests: XCTestCase {
    private struct CaseFile: Decodable {
        let comment: String?
        let cases: [BadgeCase]
    }

    private struct BadgeCase: Decodable {
        let name: String
        let mode: String
        let preferredProvider: String
        let preferredAccountId: String
        let summary: Summary
        let expected: String?
    }

    /// Repository root, derived from `#filePath` (`…/macos/Tests/LLMStatsMenuBarTests/`).
    private static let repoRoot = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent()  // LLMStatsMenuBarTests
        .deletingLastPathComponent()  // Tests
        .deletingLastPathComponent()  // macos
        .deletingLastPathComponent()  // repo root

    private static let vectorsURL = repoRoot
        .appendingPathComponent("tests")
        .appendingPathComponent("badge-cases.json")

    private func loadCases() throws -> [BadgeCase] {
        let data = try Data(contentsOf: Self.vectorsURL, options: [])
        let file = try JSONDecoder().decode(CaseFile.self, from: data)
        XCTAssertFalse(file.cases.isEmpty, "no badge cases in \(Self.vectorsURL.path)")
        return file.cases
    }

    func testVectorsFileIsPresentAndDecodable() throws {
        XCTAssertTrue(
            FileManager.default.fileExists(atPath: Self.vectorsURL.path),
            "missing \(Self.vectorsURL.path): the badge parity contract cannot be skipped"
        )
        let cases = try loadCases()
        // Guard the shape of the contract itself.
        XCTAssertGreaterThanOrEqual(cases.count, 10)
        for badgeCase in cases {
            XCTAssertFalse(badgeCase.name.isEmpty)
            XCTAssertTrue(
                ["total", "preferredProvider", "lowestPercent", "account"]
                    .contains(badgeCase.mode),
                "\(badgeCase.name): unknown mode \(badgeCase.mode)"
            )
        }
    }

    func testBadgeMatchesEveryVector() throws {
        for badgeCase in try loadCases() {
            let mode = MenuBarBadgeMode(rawValue: badgeCase.mode)
            XCTAssertNotNil(mode, "\(badgeCase.name): invalid mode")

            let actual = MenuBarBadge.value(
                mode: mode ?? .total,
                summary: badgeCase.summary,
                preferredProvider: badgeCase.preferredProvider,
                preferredAccountID: badgeCase.preferredAccountId
            )
            XCTAssertEqual(
                actual,
                badgeCase.expected,
                "\(badgeCase.name): badge drifted from the shared vector"
            )
        }
    }

    /// Keeps the numeric rounding rules themselves pinned, independent of the
    /// vector file, so a change here cannot pass by silently editing the JSON.
    func testPercentAndCurrencyRoundingRules() {
        XCTAssertEqual(
            Format.compactCurrency(7.56, code: "USD"),
            "7.56 USD",
            "values below 10 use two decimals"
        )
        XCTAssertEqual(
            Format.compactCurrency(49.58894, code: "USD"),
            "49.6 USD",
            "values from 10 use one decimal"
        )
        XCTAssertEqual(
            Format.compactCurrency(1234.5, code: "USD"),
            "1235 USD",
            "values from 100 use no decimals"
        )
        XCTAssertEqual(
            Format.compactCurrency(Double.nan, code: "USD"),
            "— USD",
            "non-finite input never renders a number"
        )
    }
}
