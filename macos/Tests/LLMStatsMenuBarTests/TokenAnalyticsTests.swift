import XCTest

@testable import LLMStatsMenuBar

final class TokenAnalyticsTests: XCTestCase {
    func testDecodesInputOutputTokenSplitFromAnalyticsResponse() throws {
        let json = """
        {
          "range": "7d",
          "total_spend_usd": 2.0,
          "total_tokens": 300,
          "total_input_tokens": 100,
          "total_output_tokens": 200,
          "is_estimated": true,
          "tokens_per_dollar": 150.0,
          "daily_data": [
            {
              "date": "2027-01-01",
              "spend_usd": 2.0,
              "tokens": 300,
              "input_tokens": 100,
              "output_tokens": 200,
              "is_estimated": true
            }
          ]
        }
        """

        let decoded = try JSONDecoder().decode(AnalyticsResponse.self, from: Data(json.utf8))
        XCTAssertEqual(decoded.totalTokens, 300)
        XCTAssertEqual(decoded.totalInputTokens, 100)
        XCTAssertEqual(decoded.totalOutputTokens, 200)
        XCTAssertTrue(decoded.isEstimated)
        XCTAssertEqual(decoded.dailyData.first?.inputTokens, 100)
        XCTAssertEqual(decoded.dailyData.first?.outputTokens, 200)
        XCTAssertEqual(decoded.dailyData.first?.isEstimated, true)
    }

    func testOlderAnalyticsPayloadDefaultsTokenSplitToZero() throws {
        let json = """
        {
          "range": "24h",
          "total_spend_usd": 1.0,
          "total_tokens": 500,
          "daily_data": [
            { "date": "2027-01-01", "spend_usd": 1.0, "tokens": 500 }
          ]
        }
        """

        let decoded = try JSONDecoder().decode(AnalyticsResponse.self, from: Data(json.utf8))
        XCTAssertEqual(decoded.totalTokens, 500)
        XCTAssertEqual(decoded.totalInputTokens, 0)
        XCTAssertEqual(decoded.totalOutputTokens, 0)
        XCTAssertFalse(decoded.isEstimated)
        XCTAssertEqual(decoded.dailyData.first?.tokens, 500)
        XCTAssertEqual(decoded.dailyData.first?.inputTokens, 0)
        XCTAssertEqual(decoded.dailyData.first?.outputTokens, 0)
    }
}
