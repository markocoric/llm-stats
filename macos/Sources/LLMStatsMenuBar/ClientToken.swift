import Foundation

/// Chooses the bearer token a settings save should use.
///
/// The client token belongs to the app, not to a server URL: it is stored once
/// in the Keychain under a fixed service and account. Resolving it without
/// looking at the URL makes the invariant explicit: editing only the Base URL
/// reuses the saved token instead of asking the user to retype a secret they
/// cannot read.
enum ClientToken {
    enum Resolution: Equatable {
        /// The field was left blank; keep the token already in use.
        case reuse(String)
        /// The user typed a new token that must be stored.
        case replace(String)
        /// Neither the field nor the Keychain holds a token.
        case missing
        /// The typed token is shorter than the minimum accepted length.
        case tooShort
    }

    /// Tokens shorter than this are rejected when typed. Tokens that are already
    /// stored (including development overrides) are reused as-is, so a URL-only
    /// change never fails on an older Keychain entry.
    static let minimumLength = 16

    static func resolve(entered: String, stored: String) -> Resolution {
        let enteredToken = entered.trimmingCharacters(in: .whitespacesAndNewlines)
        if !enteredToken.isEmpty {
            return enteredToken.count >= minimumLength
                ? .replace(enteredToken)
                : .tooShort
        }

        let storedToken = stored.trimmingCharacters(in: .whitespacesAndNewlines)
        return storedToken.isEmpty ? .missing : .reuse(storedToken)
    }
}
