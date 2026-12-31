import XCTest

@testable import LLMStatsMenuBar

final class ModelBreakdownTests: XCTestCase {
    func testDecodesServerModelBreakdown() throws {
        let json = """
        {
          "fetched_at": "2026-12-08T09:00:00Z",
          "status": "ok",
          "unit": "PERCENT",
          "model_breakdown": [
            {
              "model_name": "MiniMax-M2.7",
              "usage": 80.0,
              "unit": "PERCENT",
              "share_percentage": 80.0
            }
          ]
        }
        """

        let snapshot = try JSONDecoder().decode(Snapshot.self, from: Data(json.utf8))

        XCTAssertEqual(
            snapshot.modelBreakdown,
            [
                ModelBreakdownItem(
                    modelName: "MiniMax-M2.7",
                    usage: 80.0,
                    unit: "PERCENT",
                    sharePercentage: 80.0
                ),
            ]
        )
    }

    func testOlderServerWithoutModelBreakdownDecodesAsEmpty() throws {
        let json = """
        {
          "fetched_at": "2026-12-08T09:00:00Z",
          "status": "ok",
          "unit": "USD"
        }
        """

        let snapshot = try JSONDecoder().decode(Snapshot.self, from: Data(json.utf8))

        XCTAssertTrue(snapshot.modelBreakdown.isEmpty)
    }
}
