import XCTest

@testable import LLMStatsMenuBar

/// The bearer token is sent to the server URL on every call, so cleartext is
/// only honored for local hosts; a remote http:// URL is upgraded to https://.
final class ServerURLTests: XCTestCase {

    func testBareRemoteHostDefaultsToHttps() {
        let url = AppSettings.normalizeServerURL("stats.example.com")
        XCTAssertEqual(url?.scheme, "https")
        XCTAssertEqual(url?.host, "stats.example.com")
    }

    func testBareLocalhostDefaultsToHttp() {
        XCTAssertEqual(
            AppSettings.normalizeServerURL("localhost:8080")?.absoluteString,
            "http://localhost:8080"
        )
        XCTAssertEqual(
            AppSettings.normalizeServerURL("127.0.0.1:8080")?.absoluteString,
            "http://127.0.0.1:8080"
        )
        XCTAssertEqual(
            AppSettings.normalizeServerURL("192.168.1.10:8080")?.absoluteString,
            "http://192.168.1.10:8080"
        )
    }

    func testExplicitHttpForRemoteHostIsUpgradedToHttps() {
        let url = AppSettings.normalizeServerURL("http://stats.example.com:8080")
        XCTAssertEqual(url?.scheme, "https")
        XCTAssertEqual(url?.host, "stats.example.com")
        XCTAssertEqual(url?.port, 8080)
    }

    func testExplicitHttpForPublicIpIsUpgradedToHttps() {
        XCTAssertEqual(
            AppSettings.normalizeServerURL("http://8.8.8.8:8080")?.scheme,
            "https"
        )
    }

    func testExplicitHttpForLocalHostsIsKept() {
        for raw in [
            "http://localhost:8080",
            "http://127.0.0.1:8080",
            "http://[::1]:8080",
            "http://192.168.1.10:8080",
            "http://10.0.0.5",
            "http://172.16.0.2",
            "http://169.254.1.1",
            "http://printer.local",
        ] {
            XCTAssertEqual(
                AppSettings.normalizeServerURL(raw)?.scheme,
                "http",
                "\(raw) should stay cleartext"
            )
        }
    }

    func testApiV1SuffixIsStripped() {
        XCTAssertEqual(
            AppSettings.normalizeServerURL("https://stats.example.com/api/v1")?.absoluteString,
            "https://stats.example.com"
        )
    }

    func testIsLocalHost() {
        XCTAssertTrue(AppSettings.isLocalHost("localhost"))
        XCTAssertTrue(AppSettings.isLocalHost("nas.local"))
        XCTAssertTrue(AppSettings.isLocalHost("127.0.0.1"))
        XCTAssertTrue(AppSettings.isLocalHost("10.1.2.3"))
        XCTAssertTrue(AppSettings.isLocalHost("172.31.0.1"))
        XCTAssertTrue(AppSettings.isLocalHost("192.168.0.20"))
        XCTAssertTrue(AppSettings.isLocalHost("169.254.10.10"))
        XCTAssertTrue(AppSettings.isLocalHost("[::1]"))
        XCTAssertFalse(AppSettings.isLocalHost("8.8.8.8"))
        XCTAssertFalse(AppSettings.isLocalHost("172.32.0.1"))
        XCTAssertFalse(AppSettings.isLocalHost("stats.example.com"))
        XCTAssertFalse(AppSettings.isLocalHost("999.1.1.1"))
    }
}
