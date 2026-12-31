import XCTest

@testable import LLMStatsMenuBar

final class ExportTests: XCTestCase {
    func testExportUsesServerBytes() async throws {
        let expected = Data("{\"server\":true}".utf8)
        var requests: [(ExportFormat, URL, String)] = []
        let manager = ExportManager(download: { format, url, token in
            requests.append((format, url, token))
            return expected
        })

        let data = try await manager.export(
            format: .json,
            baseURL: URL(string: "https://stats.example.test")!,
            token: "test-token"
        )

        XCTAssertEqual(data, expected)
        XCTAssertEqual(requests.count, 1)
        XCTAssertEqual(requests.first?.0, .json)
        XCTAssertEqual(requests.first?.1.absoluteString, "https://stats.example.test")
        XCTAssertEqual(requests.first?.2, "test-token")
    }

    func testExportThrowsWhenServerReturnsNoBytes() async {
        let manager = ExportManager(download: { _, _, _ in nil })

        do {
            _ = try await manager.export(
                format: .csv,
                baseURL: URL(string: "https://stats.example.test")!,
                token: "test-token"
            )
            XCTFail("expected export to fail without server bytes")
        } catch {
            XCTAssertEqual((error as? ExportError)?.errorDescription, "Server does not support export.")
        }
    }

    func testUnconfiguredClientThrowsInsteadOfGeneratingLocally() async {
        var downloadCalled = false
        let manager = ExportManager(download: { _, _, _ in
            downloadCalled = true
            return nil
        })

        do {
            _ = try await manager.export(format: .json, baseURL: nil, token: "")
            XCTFail("expected unconfigured export to fail")
        } catch {
            XCTAssertEqual((error as? ExportError)?.errorDescription, "Server does not support export.")
        }
        XCTAssertFalse(downloadCalled)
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

    func testDownloadExportReturnsNilOn404() async {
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

final class MockURLProtocol: URLProtocol {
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
