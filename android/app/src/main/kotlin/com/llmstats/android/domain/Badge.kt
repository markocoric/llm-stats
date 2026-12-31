package com.llmstats.android.domain

/**
 * The compact metric shown by the persistent notification and the Quick Settings
 * tile.
 *
 * The server renders the badge for the requested mode and returns it in
 * `summary.badge_text`; the clients only display that value. `null` means
 * "nothing worth showing" (no accounts, all disabled, or every reading is an
 * error). Callers must fall back to a status word rather than inventing a value.
 */
object Badge {

    /** Returns the server-rendered badge for the summary. */
    fun value(
        mode: BadgeMode,
        summary: Summary,
        preferredProvider: String,
        preferredAccountId: String,
    ): String? = summary.badgeText

    /** Provider pinned first in the list, mirroring `pinnedProvider` in macOS. */
    fun pinnedProvider(
        mode: BadgeMode,
        summary: Summary?,
        preferredProvider: String,
        preferredAccountId: String,
    ): String? {
        if (mode == BadgeMode.ACCOUNT) {
            summary?.accounts?.firstOrNull { it.id == preferredAccountId }?.let {
                return it.provider
            }
        }
        return preferredProvider.ifEmpty { null }
    }
}
