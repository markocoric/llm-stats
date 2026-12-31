package com.llmstats.android.widget

import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import com.llmstats.android.data.RenderState
import com.llmstats.android.domain.AccountSummary
import com.llmstats.android.domain.BadgeMode
import com.llmstats.android.domain.Snapshot
import com.llmstats.android.domain.Summary
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** Pure widget data and size-bucket rules, independent of the Glance renderer. */
class WidgetContentTest {

    private fun account(
        id: String,
        label: String = id,
        provider: String = "ollama",
        unit: String = "PERCENT",
        remaining: Double? = 50.0,
        warning: Boolean = false,
        sortOrder: Int = 0,
        status: String = "ok",
    ) = AccountSummary(
        id = id,
        label = label,
        provider = provider,
        sortOrder = sortOrder,
        isWarning = warning,
        latest = Snapshot(
            fetchedAt = "2026-12-31T10:00:00Z",
            status = status,
            unit = unit,
            remaining = remaining,
        ),
    )

    @Test
    fun sizeBucketsSelectCompactProviderAndFullLayouts() {
        assertEquals(WidgetLayout.Compact, layoutForSize(null))
        assertEquals(WidgetLayout.Compact, layoutForSize(DpSize(110.dp, 40.dp)))
        assertEquals(WidgetLayout.Provider, layoutForSize(DpSize(180.dp, 40.dp)))
        assertEquals(WidgetLayout.Full, layoutForSize(DpSize(250.dp, 180.dp)))
    }

    @Test
    fun topAccountsPutWarningsFirstAndCapAtThree() {
        val summary = Summary(
            accounts = listOf(
                account("a", "A", sortOrder = 1),
                account("b", "B", sortOrder = 2, warning = true),
                account("c", "C", sortOrder = 0),
                account("d", "D", sortOrder = 3),
            ),
        )

        val top = widgetTopAccounts(summary)
        assertEquals(3, top.size)
        assertEquals("B", top.first().label)
        assertEquals(listOf("B", "C", "A"), top.map { it.label })
    }

    @Test
    fun badgeAndProviderUsePinnedSettingsWithStatusFallback() {
        val summary = Summary(
            badgeText = "O 98% · 75%",
            accounts = listOf(account("a", "Ollama Personal", provider = "ollama")),
        )

        assertEquals(
            "O 98% · 75%",
            widgetBadgeText(RenderState.Fresh(summary), summary, BadgeMode.TOTAL, "", ""),
        )
        assertEquals(
            "Ollama",
            widgetProviderName(summary, BadgeMode.TOTAL, "ollama", ""),
        )
        assertEquals(
            "Offline",
            widgetBadgeText(RenderState.Unreachable(null, "timeout"), null, BadgeMode.TOTAL, "", ""),
        )
    }

    @Test
    fun trendAndRemainingTextReflectWarningAndSnapshotState() {
        val healthy = Summary(accounts = listOf(account("a", remaining = 98.0)))
        val warning = Summary(
            hasWarnings = true,
            accounts = listOf(account("a", remaining = 12.0, warning = true)),
        )

        assertEquals("↑", widgetTrend(healthy, BadgeMode.TOTAL, "ollama", ""))
        assertEquals("↓", widgetTrend(warning, BadgeMode.TOTAL, "ollama", ""))
        assertEquals("98%", accountRemainingText(healthy.accounts.first()))
        assertEquals(
            "N/A",
            accountRemainingText(account("x", status = "error")),
        )
        assertTrue(accountRemainingText(account("y", remaining = null)) == "N/A")
    }
}
