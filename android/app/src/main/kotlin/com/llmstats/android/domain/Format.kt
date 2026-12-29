package com.llmstats.android.domain

import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.DateTimeParseException
import java.util.Locale

/**
 * Display helpers.
 *
 * Two deliberately different families live here:
 *
 *  - [compactCurrency] and [percent] are **locale-independent** and produce the
 *    pinned badge text. `tests/badge-cases.json` asserts their exact characters,
 *    and the Swift implementation in `macos/Sources/…/Formatting.swift` must stay
 *    byte-identical, otherwise the menu bar and the phone disagree. A device on
 *    `sr-RS` would otherwise render `49,59 US$` where the Mac shows `$49.59`.
 *
 *  - [value], [secondary], [relative] and [reset] are for the in-app list, where
 *    a localized, human-readable rendering is the right thing.
 */
object Format {

    /** Missing or unusable numeric input, rendered identically on both clients. */
    const val UNKNOWN: String = "—"

    /**
     * Badge currency text, e.g. `7.56 USD`, `49.6 USD`, `1235 USD`.
     *
     * Significant-digit rule (shared with Swift): values `>= 100` get no
     * fraction, `>= 10` one decimal, otherwise two.
     */
    fun compactCurrency(value: Double, code: String): String {
        if (!value.isFinite()) return "$UNKNOWN $code"
        val digits = when {
            value >= 100.0 -> 0
            value >= 10.0 -> 1
            else -> 2
        }
        return "${fixed(value, digits)} $code"
    }

    /** Badge percentage text: whole numbers only, half away from zero. */
    fun percent(value: Double): String {
        if (!value.isFinite()) return UNKNOWN
        return "${roundHalfAwayFromZero(value).toInt()}%"
    }

    /**
     * Rounds to [digits] decimals and renders with a mandatory `.` separator.
     *
     * Built from integer arithmetic instead of `String.format` or `NumberFormat`
     * because both consult the default locale, and this output is part of the
     * cross-platform parity contract.
     */
    internal fun fixed(value: Double, digits: Int): String {
        val scale = Math.pow(10.0, digits.toDouble())
        val rounded = roundHalfAwayFromZero(value * scale)
        val negative = rounded < 0
        val magnitude = if (negative) -rounded else rounded

        // Outside the exact-integer range of Long, fall back to no fraction at all
        // rather than printing a scientific-notation surprise into a badge.
        if (!magnitude.isFinite() || magnitude >= 1e15) {
            return (if (negative) "-" else "") + String.format(Locale.ROOT, "%.0f", magnitude)
        }

        val scaled = magnitude.toLong()
        val scaleLong = scale.toLong()
        val integerPart = scaled / scaleLong
        val fractionPart = scaled % scaleLong

        val sign = if (negative) "-" else ""
        if (digits == 0) return "$sign$integerPart"
        val fraction = fractionPart.toString().padStart(digits, '0')
        return "$sign$integerPart.$fraction"
    }

    /**
     * Rounding rule for every numeric badge output. Swift's `Double.rounded()`
     * defaults to the same rule; `Math.round` would differ for negatives, so it
     * is not used.
     */
    internal fun roundHalfAwayFromZero(value: Double): Double =
        if (value >= 0) Math.floor(value + 0.5) else Math.ceil(value - 0.5)

    /** Localized value for list rows: `PERCENT`, `TOKENS`, credits or currency. */
    fun value(value: Double?, unit: String): String {
        val numeric = value ?: return UNKNOWN
        if (!numeric.isFinite()) return UNKNOWN
        return when (unit.uppercase(Locale.ROOT)) {
            "USD", "CNY" -> currency(numeric, unit.uppercase(Locale.ROOT))
            "PERCENT" -> trimTrailingZeros(
                String.format(Locale.getDefault(), "%.1f", numeric),
            ) + "%"
            "TOKENS" -> "${compactName(numeric)} tokens"
            else -> String.format(Locale.getDefault(), "%.2f", numeric) + " credits"
        }
    }

    fun currency(value: Double, code: String): String =
        String.format(Locale.getDefault(), "%,.2f %s", value, code)

    /** `1234567` -> `1.2 M`, used for token windows. */
    fun compactName(value: Double): String {
        val absolute = kotlin.math.abs(value)
        val (divisor, suffix) = when {
            absolute >= 1_000_000_000 -> 1_000_000_000.0 to "B"
            absolute >= 1_000_000 -> 1_000_000.0 to "M"
            absolute >= 1_000 -> 1_000.0 to "K"
            else -> return String.format(Locale.getDefault(), "%.0f", value)
        }
        return trimTrailingZeros(
            String.format(Locale.getDefault(), "%.1f", value / divisor),
        ) + " " + suffix
    }

    fun compactTokens(value: Long): String = compactName(value.toDouble())

    /**
     * Secondary balance line, e.g. `46.59 USD vouchers`.
     *
     * The label map is part of the parity contract; an unmapped label falls back
     * to the raw server label rather than to a guess.
     */
    fun secondary(balance: Double, label: String?, primaryUnit: String): String {
        val secondaryUnit = when (label) {
            "purchased_usd" -> "USD"
            "weekly_remaining_percent" -> "PERCENT"
            else -> primaryUnit
        }
        val name = when (label) {
            "purchased_usd" -> "purchased"
            "granted_balance" -> "granted"
            "voucher_balance" -> "vouchers"
            "gift_balance" -> "gift"
            else -> label ?: "secondary"
        }
        return "${value(balance, secondaryUnit)} $name"
    }

    /** `just now`, `5m ago`, `3h ago`, `2d ago` — matches the macOS wording. */
    fun relative(iso: String, now: Instant = Instant.now()): String {
        val then = dateFrom(iso) ?: return "unknown"
        val seconds = now.epochSecond - then.epochSecond
        if (seconds < 45) return "just now"
        val minutes = seconds / 60
        if (minutes < 60) return "${minutes}m ago"
        val hours = minutes / 60
        if (hours < 24) return "${hours}h ago"
        return "${hours / 24}d ago"
    }

    /** `resets in 2d 6h`, `reset due`, `reset unknown`. */
    fun reset(iso: String, now: Instant = Instant.now()): String {
        val then = dateFrom(iso) ?: return "reset unknown"
        val diff = then.epochSecond - now.epochSecond
        if (diff <= 0) return "reset due"

        val minutes = diff / 60
        val days = minutes / 1440
        val hours = (minutes % 1440) / 60
        val mins = minutes % 60

        return when {
            days > 0 -> "resets in ${days}d ${hours}h"
            hours > 0 -> "resets in ${hours}h ${mins}m"
            else -> "resets in ${maxOf(1L, mins)}m"
        }
    }

    /**
     * RFC 3339 parser tolerant of the optional fractional seconds the server
     * emits depending on the provider, and of a `null`-ish empty string.
     */
    fun dateFrom(iso: String?): Instant? {
        val text = iso?.trim().orEmpty()
        if (text.isEmpty()) return null
        return try {
            Instant.parse(text)
        } catch (_: DateTimeParseException) {
            null
        }
    }

    /**
     * Short x-axis label for the history chart. Recent points carry the time
     * (`Dec 9, 14:00`); points older than two days drop it (`Dec 9`), mirroring
     * `formatShortTime` in the web dashboard. Localized, unlike the badge helpers,
     * and rendered in the device's own time zone.
     */
    fun axisLabel(iso: String?, now: Instant = Instant.now()): String {
        val date = dateFrom(iso) ?: return ""
        val zoned = date.atZone(ZoneId.systemDefault())
        val ageDays = (now.epochSecond - date.epochSecond) / 86_400
        val pattern = if (ageDays > 2) "MMM d" else "MMM d, HH:mm"
        return zoned.format(DateTimeFormatter.ofPattern(pattern, Locale.getDefault()))
    }

    /**
     * Compact y-axis label for the history chart. Currency keeps one decimal (or
     * none above 100) and token/credit values are abbreviated, so the chart's
     * fixed-width axis column stays narrow. Mirrors `formatAxisValue` on the web.
     */
    fun axisValue(value: Double, unit: String): String {
        if (!value.isFinite()) return UNKNOWN
        return when (unit.uppercase(Locale.ROOT)) {
            "PERCENT" -> "${roundHalfAwayFromZero(value).toInt()}%"
            "USD", "CNY" -> {
                val digits = if (kotlin.math.abs(value) >= 100.0) 0 else 1
                "${fixed(value, digits)} ${unit.uppercase(Locale.ROOT)}"
            }
            else -> compactName(value)
        }
    }

    /**
     * Daily burn rate for the usage chart: `$0.42/day`, `1.5%/day`.
     * Locale-independent so tests and screenshots stay stable.
     */
    fun rate(value: Double, unit: String): String {
        if (!value.isFinite()) return UNKNOWN
        val amount = when (unit.uppercase(Locale.ROOT)) {
            "USD", "CNY" -> "$" + fixed(value, 2)
            "PERCENT" -> trimTrailingZeros(String.format(Locale.ROOT, "%.1f", value)) + "%"
            "TOKENS" -> compactName(value) + " tokens"
            else -> String.format(Locale.ROOT, "%.2f", value)
        }
        return "$amount/day"
    }

    /** Projected time until exhaustion: `~12 days`, `<1 day`, `>30 days`. */
    fun daysRemaining(days: Double): String {
        if (!days.isFinite()) return UNKNOWN
        return when {
            days > 30.0 -> ">30 days"
            days < 1.0 -> "<1 day"
            else -> {
                val rounded = roundHalfAwayFromZero(days).toInt()
                "~$rounded day${if (rounded == 1) "" else "s"}"
            }
        }
    }

    private fun trimTrailingZeros(text: String): String =
        if (text.endsWith(".0")) text.dropLast(2) else text
}
