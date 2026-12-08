package com.llmstats.android.domain

/**
 * What the compact surface shows. Same four modes as the macOS menu bar, with
 * the same titles, so a user who configured the Mac gets identical behaviour.
 */
enum class BadgeMode(val storageKey: String, val title: String) {
    TOTAL("total", "Total balance"),
    PREFERRED_PROVIDER("preferredProvider", "Preferred provider"),
    LOWEST_PERCENT("lowestPercent", "Lowest remaining %"),
    ACCOUNT("account", "Specific account"),
    ;

    companion object {
        fun fromStorageKey(raw: String?): BadgeMode =
            entries.firstOrNull { it.storageKey == raw } ?: TOTAL
    }
}
