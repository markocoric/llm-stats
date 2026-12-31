import XCTest

@testable import LLMStatsMenuBar

final class HistoryAnalyticsTests: XCTestCase {
    func testDecodesServerUsageAnalytics() throws {
        let json = """
        {
          "account_id": "a1",
          "range": "7d",
          "points": [],
          "usage_analytics": {
            "total_used": 4.0,
            "avg_daily_usage": 2.0,
            "days_until_exhaustion": 7.0,
            "unit": "USD"
          }
        }
        """

        let decoded = try JSONDecoder().decode(HistoryResponse.self, from: Data(json.utf8))

        XCTAssertEqual(decoded.accountID, "a1")
        XCTAssertEqual(decoded.range, "7d")
        XCTAssertEqual(
            decoded.usageAnalytics,
            UsageAnalytics(
                totalUsed: 4.0,
                avgDailyUsage: 2.0,
                daysUntilExhaustion: 7.0,
                unit: "USD"
            )
        )
    }

    func testOlderServerWithoutUsageAnalyticsDecodesAsNil() throws {
        let json = """
        {
          "account_id": "a1",
          "range": "7d",
          "points": []
        }
        """

        let decoded = try JSONDecoder().decode(HistoryResponse.self, from: Data(json.utf8))

        XCTAssertNil(decoded.usageAnalytics)
    }

    func testDaysUntilExhaustionMayBeNull() throws {
        let json = """
        {
          "total_used": 0.0,
          "avg_daily_usage": 0.0,
          "days_until_exhaustion": null,
          "unit": "PERCENT"
        }
        """

        let decoded = try JSONDecoder().decode(UsageAnalytics.self, from: Data(json.utf8))

        XCTAssertNil(decoded.daysUntilExhaustion)
    }
}
