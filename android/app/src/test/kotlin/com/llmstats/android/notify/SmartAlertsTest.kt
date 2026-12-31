package com.llmstats.android.notify

import com.llmstats.android.data.SettingsStore
import com.llmstats.android.domain.AlertRule
import com.llmstats.android.domain.AlertType
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Smart alert rule persistence.
 *
 * Alert evaluation itself happens on the server; the client only stores the
 * rule configuration and renders `summary.active_alerts`.
 */
class SmartAlertsTest {

    private val now = 1_800_000_000_000L

    private fun rule(
        id: String = "r",
        accountId: String = "a",
        type: AlertType = AlertType.PERCENT_THRESHOLD,
        threshold: Double = 25.0,
        enabled: Boolean = true,
        lastTriggeredAt: Long? = null,
    ) = AlertRule(
        id = id,
        accountId = accountId,
        type = type,
        threshold = threshold,
        enabled = enabled,
        lastTriggeredAt = lastTriggeredAt,
    )

    @Test
    fun settingsStoreAddsUpdatesAndRemovesRules() {
        val dir = File.createTempFile("settings-alerts", "").apply { delete(); mkdirs() }
        val store = SettingsStore(File(dir, "settings.json"))
        val first = rule(id = "a1", accountId = "a1")

        store.addAlertRule(first)
        assertEquals(listOf(first), store.current.alertRules)

        // Adding the same id again must not duplicate it.
        store.addAlertRule(first)
        assertEquals(1, store.current.alertRules.size)

        store.updateAlertRule(first.copy(enabled = false, lastTriggeredAt = now))
        val updated = store.current.alertRules.single()
        assertFalse(updated.enabled)
        assertEquals(now, updated.lastTriggeredAt)

        // Reloading from disk preserves the rules.
        val reopened = SettingsStore(File(dir, "settings.json"))
        assertEquals(1, reopened.current.alertRules.size)
        assertEquals(now, reopened.current.alertRules.single().lastTriggeredAt)

        store.removeAlertRule("a1")
        assertTrue(store.current.alertRules.isEmpty())
    }
}
