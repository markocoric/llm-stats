import Foundation

enum APIError: Error, LocalizedError, Sendable {
    case invalidURL
    case unauthorized
    case rateLimited(retryAfter: Int?)
    case server(String)
    case transport(String)
    case decoding(String)

    var errorDescription: String? {
        switch self {
        case .invalidURL:
            return "The server URL is not valid."
        case .unauthorized:
            return "Invalid API token (401 Unauthorized)."
        case .rateLimited(let retryAfter):
            if let retryAfter {
                return "Rate limited. Try again in \(retryAfter)s."
            }
            return "Rate limited by the server."
        case .server(let message):
            return message
        case .transport(let message):
            return message
        case .decoding(let message):
            return "Could not read the server response: \(message)"
        }
    }
}

private struct APIErrorBody: Decodable {
    let error: APIErrorDetail
}

private struct APIErrorDetail: Decodable {
    let code: String
    let message: String
}

/// URLSession client for the llm-stats REST API. Bearer token only; provider
/// keys never leave the server.
struct APIClient {
    private let session: URLSession
    private let decoder = JSONDecoder()

    init() {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.timeoutIntervalForRequest = 20
        configuration.timeoutIntervalForResource = 150
        configuration.waitsForConnectivity = false
        configuration.requestCachePolicy = .reloadIgnoringLocalCacheData
        session = URLSession(configuration: configuration)
    }

    func summary(
        baseURL: URL,
        token: String,
        badgeMode: String = "",
        preferredProvider: String = "",
        preferredAccountID: String = ""
    ) async throws -> Summary {
        var queryItems: [URLQueryItem] = []
        if !badgeMode.isEmpty {
            queryItems.append(URLQueryItem(name: "badge_mode", value: badgeMode))
        }
        if !preferredProvider.isEmpty {
            queryItems.append(URLQueryItem(name: "preferred_provider", value: preferredProvider))
        }
        if !preferredAccountID.isEmpty {
            queryItems.append(URLQueryItem(name: "preferred_account_id", value: preferredAccountID))
        }
        return try await request(
            baseURL: baseURL,
            path: "api/v1/summary",
            method: "GET",
            token: token,
            timeout: 20,
            queryItems: queryItems
        )
    }

    func refreshAll(baseURL: URL, token: String) async throws -> Summary {
        try await request(
            baseURL: baseURL,
            path: "api/v1/refresh",
            method: "POST",
            token: token,
            timeout: 120
        )
    }

    func refreshAccount(id: String, baseURL: URL, token: String) async throws -> Summary {
        try await request(
            baseURL: baseURL,
            path: "api/v1/accounts/\(id)/refresh",
            method: "POST",
            token: token,
            timeout: 60
        )
    }

    private func request<T: Decodable>(
        baseURL: URL,
        path: String,
        method: String,
        token: String,
        timeout: TimeInterval,
        queryItems: [URLQueryItem] = []
    ) async throws -> T {
        let url = buildURL(baseURL: baseURL, path: path, queryItems: queryItems)
        var request = URLRequest(url: url)
        request.httpMethod = method
        request.timeoutInterval = timeout
        request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        request.setValue("application/json", forHTTPHeaderField: "Accept")

        let data: Data
        let response: URLResponse
        do {
            (data, response) = try await session.data(for: request)
        } catch let error as URLError {
            throw APIError.transport(Self.friendlyMessage(for: error))
        }

        guard let http = response as? HTTPURLResponse else {
            throw APIError.transport("Unexpected response from the server.")
        }

        switch http.statusCode {
        case 200...299:
            do {
                return try decoder.decode(T.self, from: data)
            } catch {
                throw APIError.decoding(error.localizedDescription)
            }
        case 401, 403:
            throw APIError.unauthorized
        case 429:
            let retryAfter = http
                .value(forHTTPHeaderField: "Retry-After")
                .flatMap(Int.init)
            throw APIError.rateLimited(retryAfter: retryAfter)
        default:
            let message = (try? decoder.decode(APIErrorBody.self, from: data))?
                .error.message ?? "Server error (HTTP \(http.statusCode))."
            throw APIError.server(message)
        }
    }

    private func buildURL(
        baseURL: URL,
        path: String,
        queryItems: [URLQueryItem] = []
    ) -> URL {
        var url = baseURL
        for component in path.split(separator: "/") {
            url.appendPathComponent(String(component))
        }
        guard !queryItems.isEmpty,
              var components = URLComponents(url: url, resolvingAgainstBaseURL: false) else {
            return url
        }
        components.queryItems = queryItems
        return components.url ?? url
    }

    private static func friendlyMessage(for error: URLError) -> String {
        switch error.code {
        case .cannotConnectToHost, .cannotFindHost:
            return "Cannot reach the server. Is it running?"
        case .notConnectedToInternet:
            return "This Mac is offline."
        case .timedOut:
            return "The server timed out."
        default:
            return error.localizedDescription
        }
    }
}
