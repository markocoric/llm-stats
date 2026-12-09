package com.llmstats.android.notify

import com.llmstats.android.data.RenderState
import com.llmstats.android.data.SettingsStore
import com.llmstats.android.domain.AccountSummary
import com.llmstats.android.domain.Snapshot
import com.llmstats.android.domain.Summary
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Expanded notification text.
 *
 * Runs on the JVM without Robolectric: `expandedSummary` is pure text over
 * (settings, state, summary), and keeping it free of the Android framework is what
 * makes the 12-line cap and the ordering rules cheap to assert. The notification
 * object itself is covered by [QuotaNotifierRenderTest].
 */
class QuotaNotifierTextTest {

    private fun settings(dir: File) = SettingsStore(File(dir, "settings.json"))

    private fun account(
        id: String,
        label: String = id,
        provider: String = "ollama",
        unit: String = "PERCENT",
        remaining: Double? = null,
        secondary: Double? = null,
        secondaryLabel: String? = null,
        warning: Boolean = false,
        resetAt: String? = null,
        windows: List<com.llmstats.android.domain.QuotaWindow> = emptyList(),
        status: String = "ok",
    ) = AccountSummary(
        id = id,
        label = label,
        provider = provider,
        enabled = true,
        warnThreshold = if (warning) 50.0 else null,
        isWarning = warning,
        latest = Snapshot(
            fetchedAt = "2026-12-09T09:00:00Z",
            status = status,
            unit = unit,
            remaining = remaining,
            secondaryBalance = secondary,
            secondaryLabel = secondaryLabel,
            resetAt = resetAt,
            windows = windows,
        ),
    )

    private fun tempDir(): File =
        File.createTempFile("llmstats", "").apply { delete(); mkdirs() }

    @Test
    fun listsEveryAccountAndEndsWithTotalsAndSyncAge() {
        val dir = tempDir()
        val store = settings(dir)
        val summary = Summary(
            generatedAt = "2026-12-09T09:00:00Z",
            totalsByCurrency = mapOf("USD" to 7.56, "CNY" to 15.0),
            accounts = listOf(
                account("a", "DeepSeek PAYG", "deepseek", "USD", 7.56),
                account("b", "MiMo", "mimo", "CNY", 15.0),
            ),
        )

        val text = QuotaNotifier.expandedSummary(store, RenderState.Fresh(summary), summary)
        val lines = text.lines()

        assertTrue("missing account a: $text", lines.any { it.contains("DeepSeek PAYG") })
        assertTrue("missing account b: $text", lines.any { it.contains("MiMo") })
        val footer = lines.last()
        assertTrue("footer lacks totals: $footer", footer.contains("7.56 USD"))
        assertTrue("footer lacks CNY total: $footer", footer.contains("15.0 CNY"))
        assertTrue("footer lacks sync age: $footer", footer.contains("synced"))
    }

    @Test
    fun warningsAreListedFirst() {
        val dir = tempDir()
        val summary = Summary(
            generatedAt = "2026-12-09T09:00:00Z",
            accounts = listOf(
                account("healthy", "Healthy", warning = false, remaining = 90.0),
                account("sick", "Sick", warning = true, remaining = 3.0),
            ),
        )

        val text = QuotaNotifier.expandedSummary(settings(dir), RenderState.Fresh(summary), summary)
        val firstAccount = text.lines().first { it.contains("Healthy") || it.contains("Sick") }
        assertTrue("warning row should come first: $text", firstAccount.contains("Sick"))
        assertTrue(
            "warning row should explain itself",
            // Same sentence as the macOS popover (`warningSubject`), so the two
            // clients never describe the same problem differently.
            text.contains("Below the warning threshold"),
        )
    }

    @Test
    fun capsLongAccountListsInsteadOfLettingThePlatformTruncate() {
        val dir = tempDir()
        val summary = Summary(
            generatedAt = "2026-12-09T09:00:00Z",
            accounts = (1..40).map { account("acc-$it", "Account $it", remaining = 50.0) },
        )

        val text = QuotaNotifier.expandedSummary(settings(dir), RenderState.Fresh(summary), summary)

        assertFalse("must not dump all 40 rows", text.contains("Account 40"))
        assertTrue("must say how many are hidden: $text", text.contains("+28 more"))
    }

    @Test
    fun failureStatesLeadTheBodyAndKeepLastKnownNumbers() {
        val dir = tempDir()
        val summary = Summary(
            generatedAt = "2026-12-09T09:00:00Z",
            accounts = listOf(account("a", "Ollama Personal", remaining = 81.0)),
        )

        val reauth = QuotaNotifier.expandedSummary(settings(dir), RenderState.Reauth(summary), summary)
        assertTrue(reauth.startsWith("Token rejected"))
        assertTrue("cached row must survive: $reauth", reauth.contains("Ollama Personal"))

        val offline = QuotaNotifier.expandedSummary(
            settings(dir),
            RenderState.Unreachable(summary, "connection refused"),
            summary,
        )
        assertTrue(offline.startsWith("Offline: connection refused"))
    }

    @Test
    fun secondaryBalancesUseTheSharedLabelMap() {
        val dir = tempDir()
        val summary = Summary(
            generatedAt = "2026-12-09T09:00:00Z",
            accounts = listOf(
                account(
                    "k", "Kimi PAYG", "kimi", "USD", 49.58894,
                    secondary = 46.58893, secondaryLabel = "voucher_balance",
                ),
                account(
                    "m", "MiMo", "mimo", "CNY", 15.0,
                    secondary = 2.5, secondaryLabel = "gift_balance",
                ),
            ),
        )

        val text = QuotaNotifier.expandedSummary(settings(dir), RenderState.Fresh(summary), summary)
        assertTrue("vouchers label missing: $text", text.contains("vouchers"))
        assertTrue("gift label missing: $text", text.contains("gift"))
    }

    @Test
    fun errorRowsSayErrorInsteadOfInventingZero() {
        val dir = tempDir()
        val summary = Summary(
            generatedAt = "2026-12-09T09:00:00Z",
            accounts = listOf(account("x", "Broken", unit = "USD", status = "error")),
        )

        val text = QuotaNotifier.expandedSummary(settings(dir), RenderState.Fresh(summary), summary)
        assertTrue(text.contains("Broken"))
        assertTrue("expected an error marker: $text", text.contains("error"))
        assertFalse("must not print a fake balance", text.contains("0.00 USD"))
    }

    @Test
    fun windowResetCountdownsAppearPerWindow() {
        val dir = tempDir()
        val summary = Summary(
            generatedAt = "2026-12-09T09:00:00Z",
            accounts = listOf(
                account(
                    "o", "Ollama Personal", remaining = 81.0,
                    // Far future so the countdown text is deterministic; a near
                    // timestamp makes this test fail once the clock passes it.
                    resetAt = "2030-01-01T00:00:00Z",
                    windows = listOf(
                        com.llmstats.android.domain.QuotaWindow(
                            label = "Weekly",
                            unit = "PERCENT",
                            remaining = 74.89,
                            resetAt = "2030-01-08T00:00:00Z",
                        ),
                    ),
                ),
            ),
        )

        val text = QuotaNotifier.expandedSummary(settings(dir), RenderState.Fresh(summary), summary)
        assertEquals(
            true,
            text.contains("Weekly 75%"),
        )
        // The soonest reset wins the row note: here the session window.
        assertTrue("expected a reset countdown: $text", text.contains("resets in"))
        // A past reset must say so rather than showing a negative countdown.
        val past = Summary(
            generatedAt = "2026-12-09T09:00:00Z",
            accounts = listOf(account("p", "Past", remaining = 50.0, resetAt = "2020-01-01T00:00:00Z")),
        )
        val pastText = QuotaNotifier.expandedSummary(settings(tempDir()), RenderState.Fresh(past), past)
        assertTrue("expected 'reset due': $pastText", pastText.contains("reset due"))
    }

    @Test
    fun nullSummaryRendersStatusWordOnly() {
        val text = QuotaNotifier.expandedSummary(
            settings(tempDir()),
            RenderState.Empty,
            null,
        )
        assertEquals("No accounts", text)
    }
}
