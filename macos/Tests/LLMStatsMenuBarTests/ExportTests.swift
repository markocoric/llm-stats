import XCTest

@testable import LLMStatsMenuBar

final class ExportTests: XCTestCase {
    private func summary() -> Summary {
        Summary(
            generatedAt: "2026-12-31T10:00:00Z",
            totalsByCurrency: ["USD": 12.5],
            hasWarnings: false,
            accounts: [
                AccountSummary(
                    id: "acc-1",
                    label: "Work, primary",
                    provider: "openai",
                    enabled: true,
                    sortOrder: 0,
                    warnThreshold: nil,
                    isWarning: false,
                    latest: Snapshot(
                        fetchedAt: "2026-12-31T09:55:00Z",
                        status: "ok",
                        errorMessage: nil,
                        unit: "USD",
                        remaining: 12.5,
                        limitTotal: 50,
                        used: 37.5,
                        secondaryBalance: nil,
                        secondaryLabel: nil,
                        resetAt: nil,
                        usage24hUsd: nil,
                        usage24hTokens: nil,
                        windows: []
                    )
                ),
            ]
        )
    }

    private func rule() -> AlertRule {
        AlertRule(
            id: "rule-1",
            accountID: "acc-1",
            type: .percentThreshold,
            threshold: 25,
            enabled: true,
            lastTriggeredAt: 1234
        )
    }

    private func budget() -> Budget {
        Budget(id: "budget-1", provider: "openai", amount: 50, currency: "USD")
    }

    func testLocalJSONContainsAllDatasets() {
        let data = ExportManager(download: { _, _, _ in nil }).localExport(
            format: .json,
            summary: summary(),
            alertRules: [rule()],
            budgets: [budget()],
            exportedAt: "2026-12-31T10:00:00Z"
        )
        let text = String(decoding: data, as: UTF8.self)

        XCTAssertTrue(text.contains("\"exported_at\""))
        XCTAssertTrue(text.contains("\"alert_rules\""))
        XCTAssertTrue(text.contains("\"budgets\""))
        XCTAssertTrue(text.contains("acc-1"))
        XCTAssertTrue(text.contains("rule-1"))
        XCTAssertTrue(text.contains("budget-1"))
    }

    func testLocalCSVEscapesAndIncludesAllSections() {
        let data = ExportManager(download: { _, _, _ in nil }).localExport(
            format: .csv,
            summary: summary(),
            alertRules: [rule()],
            budgets: [budget()],
            exportedAt: "2026-12-31T10:00:00Z"
        )
        let text = String(decoding: data, as: UTF8.self)

        XCTAssertTrue(text.contains("# Accounts"))
        XCTAssertTrue(text.contains("\"Work, primary\",openai,true"))
        XCTAssertTrue(text.contains("# Latest snapshots"))
        XCTAssertTrue(text.contains("acc-1,2026-12-31T09:55:00Z,ok,USD,12.5,50.0,37.5"))
        XCTAssertTrue(text.contains("# Alert rules"))
        XCTAssertTrue(text.contains("rule-1,acc-1,PERCENT_THRESHOLD,25.0,true,1234"))
        XCTAssertTrue(text.contains("# Budgets"))
        XCTAssertTrue(text.contains("budget-1,openai,50.0,USD"))
    }

    func testExportUsesServerBytesWhenAvailable() async {
        let expected = Data("{\"server\":true}".utf8)
        var requests: [(ExportFormat, URL, String)] = []
        let manager = ExportManager(download: { format, url, token in
            requests.append((format, url, token))
            return expected
        })

        let data = await manager.export(
            format: .json,
            baseURL: URL(string: "https://stats.example.test")!,
            token: "test-token",
            summary: summary(),
            alertRules: [rule()],
            budgets: [budget()],
            exportedAt: "2026-12-31T10:00:00Z"
        )

        XCTAssertEqual(data, expected)
        XCTAssertEqual(requests.count, 1)
        XCTAssertEqual(requests.first?.0, .json)
        XCTAssertEqual(requests.first?.1.absoluteString, "https://stats.example.test")
        XCTAssertEqual(requests.first?.2, "test-token")
    }

    func testExportFallsBackToLocalWhenServerReturnsNotFound() async {
        var requestedFormats: [ExportFormat] = []
        let manager = ExportManager(download: { format, _, _ in
            requestedFormats.append(format)
            return nil
        })

        let data = await manager.export(
            format: .csv,
            baseURL: URL(string: "https://stats.example.test")!,
            token: "test-token",
            summary: summary(),
            alertRules: [rule()],
            budgets: [budget()],
            exportedAt: "2026-12-31T10:00:00Z"
        )
        let text = String(decoding: data, as: UTF8.self)

        XCTAssertEqual(requestedFormats, [.csv])
        XCTAssertTrue(text.contains("# Accounts"))
        XCTAssertTrue(text.contains("acc-1"))
        XCTAssertTrue(text.contains("budget-1,openai,50.0,USD"))
    }

    func testUnconfiguredClientSkipsDownloadAndUsesLocalGeneration() async {
        var downloadCalled = false
        let manager = ExportManager(download: { _, _, _ in
            downloadCalled = true
            return nil
        })

        let data = await manager.export(
            format: .json,
            baseURL: nil,
            token: "",
            summary: summary(),
            alertRules: [],
            budgets: [],
            exportedAt: "2026-12-31T10:00:00Z"
        )

        XCTAssertFalse(downloadCalled)
        XCTAssertTrue(String(decoding: data, as: UTF8.self).contains("\"exported_at\""))
    }
}

final class APIClientDownloadExportTests: XCTestCase {
    override func tearDown() {
        MockURLProtocol.handler = nil
        MockURLProtocol.lastRequest = nil
        super.tearDown()
    }

    private func client() -> APIClient {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [MockURLProtocol.self]
        return APIClient(session: URLSession(configuration: configuration))
    }

    func testDownloadExportSendsFormatQueryAndReturnsBody() async throws {
        MockURLProtocol.handler = { request in
            let response = HTTPURLResponse(
                url: request.url!,
                statusCode: 200,
                httpVersion: nil,
                headerFields: ["Content-Type": "text/csv"]
            )!
            return (response, Data("csv-body".utf8))
        }

        let data = await client().downloadExport(
            format: "csv",
            baseURL: URL(string: "https://stats.example.test")!,
            token: "test-token"
        )

        XCTAssertEqual(data, Data("csv-body".utf8))
        let request = try XCTUnwrap(MockURLProtocol.lastRequest)
        XCTAssertEqual(request.url?.path, "/api/v1/export")
        let query = URLComponents(url: request.url!, resolvingAgainstBaseURL: false)?
            .queryItems
        XCTAssertEqual(query?.first(where: { $0.name == "format" })?.value, "csv")
        XCTAssertEqual(request.value(forHTTPHeaderField: "Authorization"), "Bearer test-token")
    }

    func testDownloadExportReturnsNilOn404SoCallerFallsBack() async {
        MockURLProtocol.handler = { request in
            let response = HTTPURLResponse(
                url: request.url!,
                statusCode: 404,
                httpVersion: nil,
                headerFields: nil
            )!
            return (response, Data())
        }

        let data = await client().downloadExport(
            format: "json",
            baseURL: URL(string: "https://stats.example.test")!,
            token: "test-token"
        )

        XCTAssertNil(data)
    }
}

private final class MockURLProtocol: URLProtocol {
    static var handler: ((URLRequest) -> (HTTPURLResponse, Data))?
    static var lastRequest: URLRequest?

    override class func canInit(with request: URLRequest) -> Bool {
        true
    }

    override class func canonicalRequest(for request: URLRequest) -> URLRequest {
        request
    }

    override func startLoading() {
        MockURLProtocol.lastRequest = request
        guard let handler = MockURLProtocol.handler else {
            client?.urlProtocol(self, didFailWithError: URLError(.badServerResponse))
            return
        }
        let (response, data) = handler(request)
        client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
        client?.urlProtocol(self, didLoad: data)
        client?.urlProtocolDidFinishLoading(self)
    }

    override func stopLoading() {}
}
