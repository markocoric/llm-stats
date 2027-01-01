import XCTest

@testable import LLMStatsMenuBar

final class VersionCheckTests: XCTestCase {
    func testDecodesServerVersionFromSnakeCasePayload() throws {
        let json = """
        {
          "version": "2.0.0",
          "min_client_version": "2.0.0",
          "features": ["badge_text", "active_alerts", "export"]
        }
        """
        let decoded = try JSONDecoder().decode(ServerVersion.self, from: Data(json.utf8))

        XCTAssertEqual(decoded.version, "2.0.0")
        XCTAssertEqual(decoded.minClientVersion, "2.0.0")
        XCTAssertEqual(decoded.features, ["badge_text", "active_alerts", "export"])
    }

    func testOlderServerVersionIsBlocked() {
        XCTAssertFalse(ServerVersion(version: "0.9.9", minClientVersion: "0.1.0", features: []).isSupported())
        XCTAssertFalse(ServerVersion(version: "0.1.0", minClientVersion: "0.1.0", features: []).isSupported())
        XCTAssertFalse(ServerVersion(version: "1.0.0", minClientVersion: "1.0.0", features: []).isSupported())
        XCTAssertFalse(ServerVersion(version: "1.0.1", minClientVersion: "1.0.0", features: []).isSupported())
        XCTAssertFalse(ServerVersion(version: "1.1.0", minClientVersion: "1.1.0", features: []).isSupported())
        XCTAssertFalse(ServerVersion(version: "1.1.1", minClientVersion: "1.1.1", features: []).isSupported())
        XCTAssertFalse(ServerVersion(version: "1.1.2", minClientVersion: "1.1.2", features: []).isSupported())
        XCTAssertFalse(ServerVersion(version: "1.1.3", minClientVersion: "1.1.3", features: []).isSupported())
    }

    func testCurrentAndNewerServerVersionsAreAllowed() {
        XCTAssertTrue(ServerVersion(version: "1.2.0", minClientVersion: "1.2.0", features: []).isSupported())
        XCTAssertTrue(ServerVersion(version: "1.3.0", minClientVersion: "1.2.0", features: []).isSupported())
        XCTAssertTrue(ServerVersion(version: "10.0.0", minClientVersion: "1.1.0", features: []).isSupported())
    }

    func testVersionComparisonIsNumericNotLexicographic() {
        XCTAssertGreaterThan(ServerVersion.compareVersions("10.0.0", "2.0.0"), 0)
        XCTAssertGreaterThan(ServerVersion.compareVersions("2.10.0", "2.9.9"), 0)
        XCTAssertEqual(ServerVersion.compareVersions("2.0", "2.0.0"), 0)
    }

    func testServerVersionEndpointCall() async throws {
        MockURLProtocol.handler = { request in
            let response = HTTPURLResponse(
                url: request.url!,
                statusCode: 200,
                httpVersion: nil,
                headerFields: ["Content-Type": "application/json"]
            )!
            let body = """
            {"version":"2.0.0","min_client_version":"2.0.0","features":["export"]}
            """
            return (response, Data(body.utf8))
        }
        defer {
            MockURLProtocol.handler = nil
            MockURLProtocol.lastRequest = nil
        }

        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [MockURLProtocol.self]
        let client = APIClient(session: URLSession(configuration: configuration))

        let version = try await client.serverVersion(
            baseURL: URL(string: "https://stats.example.test")!,
            token: "test-token"
        )

        XCTAssertEqual(version.version, "2.0.0")
        let request = try XCTUnwrap(MockURLProtocol.lastRequest)
        XCTAssertEqual(request.url?.path, "/api/v1/version")
    }
}
