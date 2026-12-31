import Foundation

enum ExportFormat: String, Sendable {
    case json
    case csv
}

enum ExportError: LocalizedError {
    case serverUnsupported

    var errorDescription: String? {
        "Server does not support export."
    }
}

/// Downloads the server-generated export document.
struct ExportManager {
    typealias Downloader = (ExportFormat, URL, String) async -> Data?

    private let download: Downloader

    init(client: APIClient = APIClient()) {
        self.download = { format, baseURL, token in
            await client.downloadExport(
                format: format.rawValue,
                baseURL: baseURL,
                token: token
            )
        }
    }

    init(download: @escaping Downloader) {
        self.download = download
    }

    func export(format: ExportFormat, baseURL: URL?, token: String) async throws -> Data {
        guard let baseURL, !token.isEmpty,
              let remote = await download(format, baseURL, token) else {
            throw ExportError.serverUnsupported
        }
        return remote
    }
}
