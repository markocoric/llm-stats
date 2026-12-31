import XCTest

@testable import LLMStatsMenuBar

final class QuotaAnalyticsTests: XCTestCase {
    func testDecodesPerQuotaProviderUsage() throws {
        let json = """
        {
          "provider": "mistral",
          "total_usage_usd": 5.0,
          "total_usage_tokens": 0,
          "quotas": [
            {
              "quota_type": "api_budget",
              "quota_label": "API Budget",
              "usage_usd": 3.0,
              "usage_tokens": 0
            },
            {
              "quota_type": "vibe_budget",
              "quota_label": "Vibe Budget",
              "usage_usd": 2.0,
              "usage_tokens": 0
            }
          ]
        }
        """

        let decoded = try JSONDecoder().decode(ProviderUsage.self, from: Data(json.utf8))

        XCTAssertEqual(decoded.provider, "mistral")
        XCTAssertEqual(decoded.totalUsageUsd, 5.0)
        XCTAssertEqual(decoded.quotas.count, 2)
        XCTAssertEqual(decoded.quotas[0].quotaType, "api_budget")
        XCTAssertEqual(decoded.quotas[0].quotaLabel, "API Budget")
        XCTAssertEqual(decoded.quotas[1].quotaType, "vibe_budget")
    }
}
