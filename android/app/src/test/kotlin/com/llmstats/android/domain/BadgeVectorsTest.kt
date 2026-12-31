package com.llmstats.android.domain

import java.io.File
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Runs the cross-platform badge vectors from `tests/badge-cases.json`.
 *
 * The same file drives `BadgeVectorsTests` in the macOS suite, so a badge change
 * that is not made on both platforms fails here. The file is resolved from the
 * repository root passed by Gradle and a missing file is an error, never a skip:
 * a silently skipped parity test is worse than none.
 */
class BadgeVectorsTest {

    @Serializable
    private data class CaseFile(
        val comment: String? = null,
        val cases: List<BadgeCase>,
    )

    @Serializable
    private data class BadgeCase(
        val name: String,
        val mode: String,
        @SerialName("preferredProvider") val preferredProvider: String = "",
        @SerialName("preferredAccountId") val preferredAccountId: String = "",
        val summary: Summary,
        val expected: String? = null,
    )

    private val json = Json {
        ignoreUnknownKeys = true
        coerceInputValues = false
    }

    private fun vectorsFile(): File {
        val root = System.getProperty("llmstats.repoRoot")
        assertNotNull("Gradle must pass -Dllmstats.repoRoot", root)
        val file = File(root, "tests/badge-cases.json")
        assertTrue(
            "missing badge parity vectors at ${file.absolutePath}",
            file.isFile,
        )
        return file
    }

    private fun cases(): List<BadgeCase> =
        json.decodeFromString(CaseFile.serializer(), vectorsFile().readText()).cases

    @Test
    fun vectorsFileIsPresentAndWellFormed() {
        val loaded = cases()
        assertTrue("no badge cases found", loaded.size >= 10)
        for (badgeCase in loaded) {
            assertTrue(badgeCase.name.isNotBlank())
            assertNotNull(
                "${badgeCase.name}: unknown mode ${badgeCase.mode}",
                BadgeMode.entries.firstOrNull { it.storageKey == badgeCase.mode },
            )
        }
    }

    @Test
    fun badgeMatchesEveryVector() {
        val failures = mutableListOf<String>()
        for (badgeCase in cases()) {
            val mode = BadgeMode.fromStorageKey(badgeCase.mode)
            val actual = Badge.value(
                mode = mode,
                summary = badgeCase.summary,
                preferredProvider = badgeCase.preferredProvider,
                preferredAccountId = badgeCase.preferredAccountId,
            )
            if (actual != badgeCase.expected) {
                failures +=
                    "${badgeCase.name}: expected ${badgeCase.expected?.let { "\"$it\"" } ?: "null"} " +
                    "but was ${actual?.let { "\"$it\"" } ?: "null"}"
            }
        }
        assertEquals(
            "badge drifted from the shared vectors:\n" + failures.joinToString("\n"),
            emptyList<String>(),
            failures,
        )
    }

    @Test
    fun serverBadgeTextTakesPrecedenceOverLocalCalculation() {
        val summary = Summary(
            totalsByCurrency = mapOf("USD" to 7.56),
            accounts = emptyList(),
            badgeText = "O 83%",
        )
        for (mode in BadgeMode.entries) {
            assertEquals(
                "server badge must win in ${mode.storageKey} mode",
                "O 83%",
                Badge.value(mode, summary, "ollama", "acc-1"),
            )
        }
    }

    @Test
    fun missingServerBadgeTextFallsBackToLocalCalculation() {
        val summary = Summary(
            totalsByCurrency = mapOf("USD" to 7.56),
            accounts = emptyList(),
            badgeText = null,
        )
        assertEquals("7.56 USD", Badge.value(BadgeMode.TOTAL, summary, "", ""))
    }

    /**
     * Pins the rounding rules directly, so a vector file edit alone cannot make
     * the suite green.
     */
    @Test
    fun roundingRulesAreLocaleIndependent() {
        val defaultLocale = java.util.Locale.getDefault()
        java.util.Locale.setDefault(java.util.Locale.forLanguageTag("sr-RS"))
        try {
            assertEquals("7.56 USD", Format.compactCurrency(7.56, "USD"))
            assertEquals("49.6 USD", Format.compactCurrency(49.58894, "USD"))
            assertEquals("1235 USD", Format.compactCurrency(1234.5, "USD"))
            assertEquals("— USD", Format.compactCurrency(Double.NaN, "USD"))
            assertEquals("7%", Format.percent(6.5))
            assertEquals("78%", Format.percent(77.5))
            // 1234.4999 rounds down to 1234 at zero decimals; asserting the
            // boundary keeps the rounding rule honest.
            assertEquals("1234 USD", Format.compactCurrency(1234.4999, "USD"))
            // The Serbian locale uses a comma separator and a trailing symbol;
            // the badge must ignore both.
            assertEquals("7.56 USD", Format.compactCurrency(7.56, "USD"))
        } finally {
            java.util.Locale.setDefault(defaultLocale)
        }
    }

    @Test
    fun halfAwayFromZeroMatchesSwiftRounded() {
        // Swift's Double.rounded() is half-away-from-zero; Math.round(x+0.5)
        // would differ for negatives, which is why it is not used.
        assertEquals(7L, Format.roundHalfAwayFromZero(6.5).toLong())
        assertEquals(6L, Format.roundHalfAwayFromZero(6.49).toLong())
        assertEquals(-7L, Format.roundHalfAwayFromZero(-6.5).toLong())
        assertEquals(0L, Format.roundHalfAwayFromZero(0.4).toLong())
        assertEquals(1L, Format.roundHalfAwayFromZero(0.5).toLong())
    }

    @Test
    fun negativeAndZeroBalancesRenderAsSignedNumbers() {
        assertEquals("-3.75 USD", Format.compactCurrency(-3.75, "USD"))
        assertEquals("0.00 USD", Format.compactCurrency(0.0, "USD"))
        // A debt must never look like an available balance.
        assertEquals("-3.75 USD", Format.compactCurrency(-3.7504, "USD"))
    }
}
