import Foundation

/// Pure menu bar badge lookup, kept separate from the observable model so it can
/// be compiled and checked without AppKit/Keychain/ServiceManagement.
///
/// The server renders the badge for the requested mode and returns it in
/// `summary.badgeText`; the client only displays that value. `nil` means
/// "nothing worth showing".
enum MenuBarBadge {
    static func value(
        mode: MenuBarBadgeMode,
        summary: Summary,
        preferredProvider: String,
        preferredAccountID: String
    ) -> String? {
        summary.badgeText
    }

    /// The provider pinned first in the popover. In account mode the account's
    /// provider wins; otherwise the explicit preferred provider is used.
    static func pinnedProvider(
        mode: MenuBarBadgeMode,
        summary: Summary?,
        preferredProvider: String,
        preferredAccountID: String
    ) -> String? {
        if mode == .account,
           let account = summary?.accounts.first(where: { $0.id == preferredAccountID }) {
            return account.provider
        }
        return preferredProvider.isEmpty ? nil : preferredProvider
    }
}
