package com.llmstats.android.domain

/**
 * The compact metric shown by the persistent notification and the Quick Settings
 * tile.
 *
 * This is a direct port of `MenuBarBadge` in `macos/Sources/LLMStatsMenuBar/`
 * and both implementations are pinned by `tests/badge-cases.json`. Keep the
 * rules in sync deliberately: the number is the entire product, and two clients
 * disagreeing about it destroys trust in both.
 *
 * Nullability note: `null` means "nothing worth showing" (no accounts, all
 * disabled, or every reading is an error). Callers must fall back to a status
 * word rather than inventing a value.
 */
object Badge {

    /** Separator between quota windows, e.g. `O 83% · 75%`. */
    private const val SEPARATOR = " · "

    /**
     * Tolerance for "this window is the same quota as the primary metric".
     * Matches the macOS `0.005` guard, which in turn mirrors the server's
     * `matches_primary`.
     */
    private const val PRIMARY_EPSILON = 0.005

    fun value(
        mode: BadgeMode,
        summary: Summary,
        preferredProvider: String,
        preferredAccountId: String,
    ): String? {
        // Prefer the server-rendered badge when present; older servers omit it
        // and fall through to the local calculation below.
        summary.badgeText?.let { return it }

        return when (mode) {
            BadgeMode.TOTAL -> totalBadge(summary)

            BadgeMode.LOWEST_PERCENT -> lowestPercentBadge(summary) ?: totalBadge(summary)

            BadgeMode.PREFERRED_PROVIDER -> {
                val text = preferredProvider
                    .takeIf { it.isNotEmpty() }
                    ?.let { providerBadge(it, summary) }
                if (text == null) {
                    totalBadge(summary)
                } else {
                    "${ProviderCatalog.shortCode(preferredProvider)} $text"
                }
            }

            BadgeMode.ACCOUNT -> {
                val account = preferredAccountId
                    .takeIf { it.isNotEmpty() }
                    ?.let { id -> summary.accounts.firstOrNull { it.id == id } }
                val text = account?.let { accountBadge(it) }
                if (account == null || text == null) {
                    totalBadge(summary)
                } else {
                    "${ProviderCatalog.shortCode(account.provider)} $text"
                }
            }
        }
    }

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

    private fun totalBadge(summary: Summary): String? {
        val usd = summary.totalsByCurrency["USD"]
        if (usd != null && usd.isFinite() && usd > 0) return Format.compactCurrency(usd, "USD")

        val cny = summary.totalsByCurrency["CNY"]
        if (cny != null && cny.isFinite() && cny > 0) return Format.compactCurrency(cny, "CNY")

        return lowestPercentBadge(summary)
    }

    private fun lowestPercentBadge(summary: Summary): String? =
        summary.accounts
            .filter { it.enabled }
            .mapNotNull { it.latest?.let(::lowestPercent) }
            .minOrNull()
            ?.let { Format.percent(it) }

    private fun providerBadge(provider: String, summary: Summary): String? {
        val accounts = summary.accounts.filter { it.provider == provider && it.enabled }

        // For mixed plans the time-limit percentage is the urgent metric; a
        // specific account is needed for an exact credit balance.
        accounts
            .mapNotNull { it.latest?.let(::lowestPercent) }
            .minOrNull()
            ?.let { return Format.percent(it) }

        for (code in listOf("USD", "CNY")) {
            var total = 0.0
            val windowValues = mutableListOf<String>()

            for (account in accounts) {
                val snapshot = account.latest ?: continue
                if (!snapshot.isOK || snapshot.unit != code) continue
                val remaining = snapshot.remaining ?: continue
                if (!remaining.isFinite()) continue
                total += remaining

                // Collect USD windows (e.g., Mistral vibe_budget)
                for (window in snapshot.windows) {
                    if (window.unit != code) continue
                    val windowRemaining = window.remaining ?: continue
                    if (!windowRemaining.isFinite()) continue
                    // Skip if this window matches primary (dedup)
                    if (representsPrimary(windowRemaining, window.resetAt, snapshot)) continue
                    val shortLabel = shortenWindowLabel(window.label)
                    windowValues.add("$shortLabel: ${Format.compactCurrency(windowRemaining, code)}")
                }
            }

            if (total.isFinite() && total > 0) {
                val primaryText = Format.compactCurrency(total, code)
                return if (windowValues.isNotEmpty()) {
                    "$primaryText$SEPARATOR${windowValues.joinToString(SEPARATOR)}"
                } else {
                    primaryText
                }
            }
        }

        return null
    }

    /** Shorten window labels for badge display (width-limited). */
    private fun shortenWindowLabel(label: String): String = when {
        label.contains("Vibe", ignoreCase = true) -> "Vibe"
        label.contains("API", ignoreCase = true) -> "API"
        label.contains("Session", ignoreCase = true) -> "Session"
        label.contains("Weekly", ignoreCase = true) -> "Weekly"
        label.contains("Monthly", ignoreCase = true) -> "Monthly"
        else -> label.take(10) // Truncate long labels
    }

    /**
     * Badge for one account.
     *
     * A time-limit plan carries more than one window (a short session plus a
     * 7-day window), and hiding the weekly number behind a healthy session value
     * defeats the purpose, so every percentage window is shown in server order:
     * `98% · 75%`. Currency accounts keep their exact balance.
     */
    private fun accountBadge(account: AccountSummary): String? {
        val snapshot = account.latest ?: return null
        if (!snapshot.isOK) return null

        val percentages = percentWindows(snapshot)
        if (percentages.size > 1) {
            return percentages.joinToString(SEPARATOR) { Format.percent(it) }
        }
        if (percentages.size == 1) {
            // Whole numbers only: width-limited surfaces have no room for a
            // decimal, and a localized formatter would print "56,3".
            return Format.percent(percentages.first())
        }

        val remaining = snapshot.remaining ?: return null
        if (!remaining.isFinite()) return null

        val unit = snapshot.unit.uppercase()
        val primaryText = when (unit) {
            "USD", "CNY" -> Format.compactCurrency(remaining, unit)
            else -> Format.value(remaining, unit)
        }

        // For currency accounts, also show windows (e.g., Mistral vibe_budget)
        if (unit == "USD" || unit == "CNY") {
            val windowValues = mutableListOf<String>()
            for (window in snapshot.windows) {
                if (window.unit != unit) continue
                val windowRemaining = window.remaining ?: continue
                if (!windowRemaining.isFinite()) continue
                if (representsPrimary(windowRemaining, window.resetAt, snapshot)) continue
                val shortLabel = shortenWindowLabel(window.label)
                windowValues.add("$shortLabel: ${Format.compactCurrency(windowRemaining, unit)}")
            }
            if (windowValues.isNotEmpty()) {
                return "$primaryText$SEPARATOR${windowValues.joinToString(SEPARATOR)}"
            }
        }

        return primaryText
    }

    /**
     * Remaining percentages in display order: the primary metric (the short
     * session window) first, then any additional `PERCENT` windows. Windows in
     * other units never mix into a percentage badge.
     */
    private fun percentWindows(snapshot: Snapshot): List<Double> {
        if (!snapshot.isOK || snapshot.unit != "PERCENT") return emptyList()

        val percentages = mutableListOf<Double>()
        snapshot.remaining?.takeIf { it.isFinite() }?.let { percentages.add(it) }

        for (window in snapshot.windows) {
            if (window.unit != "PERCENT") continue
            val remaining = window.remaining?.takeIf { it.isFinite() } ?: continue
            // The API already drops the window that became the primary metric;
            // guard anyway so a duplicate can never render as "98% · 98% · 75%".
            if (representsPrimary(remaining, window.resetAt, snapshot)) continue
            percentages.add(remaining)
        }
        return percentages
    }

    /** True when a window is the same quota the primary metric already reports. */
    private fun representsPrimary(
        remaining: Double,
        resetAt: String?,
        snapshot: Snapshot,
    ): Boolean {
        val primary = snapshot.remaining?.takeIf { it.isFinite() } ?: return false
        return kotlin.math.abs(primary - remaining) < PRIMARY_EPSILON &&
            resetAt == snapshot.resetAt
    }

    /** Most urgent percentage on a snapshot, mirroring the server's `is_warning`. */
    private fun lowestPercent(snapshot: Snapshot): Double? =
        percentWindows(snapshot).minOrNull()
}
