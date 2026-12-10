package com.llmstats.android.notify

import com.llmstats.android.data.RenderState
import com.llmstats.android.domain.AccountSummary
import com.llmstats.android.domain.QuotaWindow
import com.llmstats.android.domain.Snapshot
import com.llmstats.android.domain.Summary
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Expanded notification rows.
 *
 * Pure JVM: [QuotaNotifier.expandedRows] returns plain data, so ordering, the
 * line cap and readability rules are cheap to assert without Robolectric. The
 * spans and InboxStyle itself are only built in the real notification.
 */
class QuotaNotifierTextTest {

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
        windows: List<QuotaWindow> = emptyList(),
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
    fun everyAccountGetsOneShortRowAndTotalsGoToTheSummary() {
        val summary = Summary(
            generatedAt = "2026-12-09T09:00:00Z",
            totalsByCurrency = mapOf("USD" to 7.56, "CNY" to 15.0),
            accounts = listOf(
                account("a", "DeepSeek PAYG", "deepseek", "USD", 7.56),
                account("b", "MiMo", "mimo", "CNY", 15.0),
            ),
        )

        val rows = QuotaNotifier.expandedRows(RenderState.Fresh(summary), summary)
        assertEquals(2, rows.size)
        assertEquals("DeepSeek PAYG", rows[0].label)
        assertEquals("MiMo", rows[1].label)
        assertFalse("secondary balances must not crowd the notification", rows[0].value.contains("granted"))

        val footer = QuotaNotifier.summaryLine(summary)
        assertTrue("footer lacks totals: $footer", footer.contains("7.56 USD"))
        assertTrue("footer lacks CNY total: $footer", footer.contains("15.0 CNY"))
        assertTrue("footer lacks sync age: $footer", footer.contains("synced"))
    }

    @Test
    fun warningsAreListedFirst() {
        val summary = Summary(
            generatedAt = "2026-12-09T09:00:00Z",
            accounts = listOf(
                account("healthy", "Healthy", warning = false, remaining = 90.0),
                account("sick", "Sick", warning = true, remaining = 3.0),
            ),
        )

        val rows = QuotaNotifier.expandedRows(RenderState.Fresh(summary), summary)
        assertEquals("Sick", rows.first().label)
        assertTrue("warning flag must reach the span renderer", rows.first().warning)
        assertFalse("healthy row must not be marked as warning", rows[1].warning)
    }

    @Test
    fun capsLongAccountListsInsteadOfLettingThePlatformTruncate() {
        val summary = Summary(
            generatedAt = "2026-12-09T09:00:00Z",
            accounts = (1..40).map { account("acc-$it", "Account $it", remaining = 50.0) },
        )

        val rows = QuotaNotifier.expandedRows(RenderState.Fresh(summary), summary)
        assertEquals("6 account rows + one '+N more' line", 7, rows.size)
        assertEquals(RowKind.MORE, rows.last().kind)
        assertEquals("+34 more", rows.last().label)
        assertFalse("must not dump all 40 rows", rows.any { it.label == "Account 40" })
    }

    @Test
    fun failureStatesLeadTheBodyAndKeepLastKnownNumbers() {
        val summary = Summary(
            generatedAt = "2026-12-09T09:00:00Z",
            accounts = listOf(account("a", "Ollama Personal", remaining = 81.0)),
        )

        val reauth = QuotaNotifier.expandedRows(RenderState.Reauth(summary), summary)
        assertEquals(RowKind.STATUS, reauth.first().kind)
        assertTrue("cached row must survive", reauth.any { it.label == "Ollama Personal" })

        val offline = QuotaNotifier.expandedRows(
            RenderState.Unreachable(summary, "connection refused"),
            summary,
        )
        assertTrue(offline.first().label.contains("Offline: connection refused"))
    }

    @Test
    fun rowsStayShortEnoughToReadInTheShade() {
        // Regression guard for the original complaint: a BigTextStyle line that
        // carried label + value + windows + secondary + plan + warning + reset
        // wrapped into two or three visual lines per account.
        val summary = Summary(
            generatedAt = "2026-12-09T09:00:00Z",
            accounts = listOf(
                account(
                    "k", "Kimi PAYG", "kimi", "USD", 49.58894,
                    secondary = 46.58893, secondaryLabel = "voucher_balance",
                    resetAt = "2030-01-01T00:00:00Z",
                ),
                account(
                    "m", "MiMo Personal", "mimo", "CNY", 12.5,
                    secondary = 2.5, secondaryLabel = "gift_balance",
                    windows = listOf(
                        QuotaWindow(label = "Weekly", unit = "PERCENT", remaining = 74.89),
                    ),
                ),
            ),
        )

        val rows = QuotaNotifier.expandedRows(RenderState.Fresh(summary), summary)
        for (row in rows) {
            assertTrue(
                "row too long to scan in a notification: ${row.label} / ${row.value}",
                (row.label + row.value).length < 45,
            )
        }
        val plain = QuotaNotifier.expandedSummary(RenderState.Fresh(summary), summary)
        assertFalse("no reset countdowns in the short rows: $plain", plain.contains("resets in"))
        assertFalse("no secondary balances: $plain", plain.contains("vouchers"))
    }

    @Test
    fun percentWindowsBecomeShortNumbersNotLabelledSentences() {
        val summary = Summary(
            generatedAt = "2026-12-09T09:00:00Z",
            accounts = listOf(
                account(
                    "o", "Ollama Personal", remaining = 81.0,
                    windows = listOf(
                        QuotaWindow(label = "Weekly", unit = "PERCENT", remaining = 74.89),
                    ),
                ),
            ),
        )

        val row = QuotaNotifier.expandedRows(RenderState.Fresh(summary), summary).first()
        assertTrue("expected the compact weekly value: ${row.value}", row.value.contains("75%"))
        assertFalse("window labels make lines long", row.value.contains("Weekly"))
        assertTrue("primary value must still be present", row.value.contains("81%"))
    }

    @Test
    fun errorRowsSayErrorInsteadOfInventingZero() {
        val summary = Summary(
            generatedAt = "2026-12-09T09:00:00Z",
            accounts = listOf(account("x", "Broken", unit = "USD", status = "error")),
        )

        val row = QuotaNotifier.expandedRows(RenderState.Fresh(summary), summary).first()
        assertEquals("Broken", row.label)
        assertEquals("error", row.value)
        assertFalse("must not print a fake balance", row.value.contains("0.00 USD"))
    }

    @Test
    fun nullSummaryRendersStatusWordOnly() {
        val rows = QuotaNotifier.expandedRows(RenderState.Empty, null)
        assertEquals(1, rows.size)
        assertEquals(RowKind.STATUS, rows.first().kind)
        assertEquals("No accounts", QuotaNotifier.expandedSummary(RenderState.Empty, null))
    }
}
