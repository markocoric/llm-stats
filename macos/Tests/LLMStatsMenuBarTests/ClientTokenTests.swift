import XCTest

@testable import LLMStatsMenuBar

/// The client token is global to the app, not scoped to the server URL, so a
/// URL-only save must reuse whatever is already stored instead of demanding
/// the secret again.
final class ClientTokenTests: XCTestCase {
    private let stored = "stored-client-api-token"

    func testBlankFieldReusesStoredToken() {
        XCTAssertEqual(
            ClientToken.resolve(entered: "", stored: stored),
            .reuse(stored)
        )
    }

    func testWhitespaceOnlyFieldReusesStoredToken() {
        XCTAssertEqual(
            ClientToken.resolve(entered: "  \n\t ", stored: stored),
            .reuse(stored)
        )
    }

    func testEnteredTokenReplacesStoredToken() {
        let entered = "a-new-client-api-token"

        XCTAssertEqual(
            ClientToken.resolve(entered: entered, stored: stored),
            .replace(entered)
        )
    }

    func testEnteredTokenIsTrimmedBeforeUse() {
        let entered = "  a-new-client-api-token  "

        XCTAssertEqual(
            ClientToken.resolve(entered: entered, stored: stored),
            .replace("a-new-client-api-token")
        )
    }

    func testMissingTokenIsReportedWhenNothingIsEnteredOrStored() {
        XCTAssertEqual(ClientToken.resolve(entered: "", stored: ""), .missing)
        XCTAssertEqual(ClientToken.resolve(entered: "   ", stored: "  "), .missing)
    }

    func testShortEnteredTokenIsRejectedEvenWhenATokenIsStored() {
        // Typing a new token is a deliberate replacement, so it must meet the
        // minimum length; silently keeping the old one would hide the typo.
        XCTAssertEqual(
            ClientToken.resolve(entered: "short", stored: stored),
            .tooShort
        )
    }

    func testStoredTokenIsReusedRegardlessOfLength() {
        // Development overrides and older Keychain entries can be shorter than
        // the floor for new input. Reusing them must not fail a URL-only save.
        XCTAssertEqual(
            ClientToken.resolve(entered: "", stored: "dev-token"),
            .reuse("dev-token")
        )
    }

    func testStoredTokenIsTrimmedBeforeReuse() {
        XCTAssertEqual(
            ClientToken.resolve(entered: "", stored: "  \(stored)\n"),
            .reuse(stored)
        )
    }
}
