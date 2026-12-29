package com.llmstats.android.notify

import com.llmstats.android.data.SettingsStore
import com.llmstats.android.domain.AccountSummary
import com.llmstats.android.domain.AlertRule
import com.llmstats.android.domain.AlertType
import com.llmstats.android.domain.Snapshot
import com.llmstats.android.domain.Summary
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Smart alert rule evaluation.
 *
 * Pure JVM because the actual notification posting lives in AlertNotifier; the
 * interesting rules are threshold math, cooldowns and account filtering.
 */
class SmartAlertsTest {

    private val now = 1_800_000_000_000L
    private val day = 24L * 60 * 60 * 1000
    private val week = 7 * day

    private fun account(
        id: String = "a",
        remaining: Double? = 50.0,
        limit: Double? = 100.0,
        unit: String = "PERCENT",
        status: String = "ok",
        enabled: Boolean = true,
    ) = AccountSummary(
        id = id,
        label = id,
        provider = "ollama",
        enabled = enabled,
        latest = Snapshot(
            status = status,
            unit = unit,
            remaining = remaining,
            limitTotal = limit,
        ),
    )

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

    private fun triggered(summary: Summary, rules: List<AlertRule>): List<TriggeredAlert> =
        QuotaNotifier.triggeredAlerts(summary, rules, now)

    @Test
    fun percentThresholdFiresAtOrBelowTheThreshold() {
        val below = triggered(
            Summary(accounts = listOf(account(remaining = 24.0))),
            listOf(rule(threshold = 25.0)),
        )
        assertEquals(1, below.size)
        assertEquals(now, below.single().rule.lastTriggeredAt)
    }

    @Test
    fun percentThresholdFiresAtExactBoundary() {
        val atBoundary = triggered(
            Summary(accounts = listOf(account(remaining = 25.0))),
            listOf(rule(threshold = 25.0)),
        )
        assertEquals(1, atBoundary.size)
    }

    @Test
    fun percentThresholdStaysQuietAfterFiringWithinTheCooldown() {
        val summary = Summary(accounts = listOf(account(remaining = 5.0)))
        val rules = listOf(rule(threshold = 25.0, lastTriggeredAt = now - day + 1))

        assertTrue(triggered(summary, rules).isEmpty())
    }

    @Test
    fun percentThresholdReArmsAfterTheCooldown() {
        val summary = Summary(accounts = listOf(account(remaining = 5.0)))
        val rules = listOf(rule(threshold = 25.0, lastTriggeredAt = now - day))

        assertEquals(1, triggered(summary, rules).size)
    }

    @Test
    fun multiplePercentPresetsFireIndependently() {
        val summary = Summary(accounts = listOf(account(remaining = 4.0)))
        val rules = listOf(
            rule(id = "25", threshold = 25.0),
            rule(id = "10", threshold = 10.0),
            rule(id = "5", threshold = 5.0),
        )

        val ids = triggered(summary, rules).map { it.rule.id }
        assertEquals(listOf("25", "10", "5"), ids)
    }

    @Test
    fun exhaustedRuleRequiresZeroOrLess() {
        val positive = Summary(accounts = listOf(account(remaining = 1.0)))
        val zero = Summary(accounts = listOf(account(remaining = 0.0)))
        val rules = listOf(rule(type = AlertType.QUOTA_EXHAUSTED, threshold = 0.0))

        assertTrue(triggered(positive, rules).isEmpty())
        assertEquals(1, triggered(zero, rules).size)
    }

    @Test
    fun summaryRulesUseTheirOwnIntervals() {
        val summary = Summary(accounts = listOf(account(remaining = 80.0)))
        val daily = rule(type = AlertType.DAILY_SUMMARY, threshold = 0.0)
        val weekly = rule(type = AlertType.WEEKLY_SUMMARY, threshold = 0.0)

        assertEquals(2, triggered(summary, listOf(daily, weekly)).size)
        assertTrue(triggered(summary, listOf(daily.copy(lastTriggeredAt = now - day + 1))).isEmpty())
        assertTrue(triggered(summary, listOf(weekly.copy(lastTriggeredAt = now - week + 1))).isEmpty())
        assertEquals(1, triggered(summary, listOf(daily.copy(lastTriggeredAt = now - day))).size)
        assertEquals(1, triggered(summary, listOf(weekly.copy(lastTriggeredAt = now - week))).size)
    }

    @Test
    fun disabledRulesAccountsAndErrorSnapshotsAreSkipped() {
        val errorSummary = Summary(accounts = listOf(account(status = "error")))
        assertTrue(
            triggered(errorSummary, listOf(rule(threshold = 100.0))).isEmpty(),
        )

        val disabledAccount = Summary(accounts = listOf(account(enabled = false, remaining = 0.0)))
        assertTrue(triggered(disabledAccount, listOf(rule(threshold = 100.0))).isEmpty())

        val enabledSummary = Summary(accounts = listOf(account(remaining = 0.0)))
        assertTrue(triggered(enabledSummary, listOf(rule(enabled = false, threshold = 100.0))).isEmpty())
    }

    @Test
    fun nonPositiveOrMissingLimitDoesNotTriggerPercentRules() {
        val noLimit = Summary(accounts = listOf(account(remaining = 5.0, limit = null)))
        val zeroLimit = Summary(accounts = listOf(account(remaining = 5.0, limit = 0.0)))
        val rules = listOf(rule(threshold = 25.0))

        assertTrue(triggered(noLimit, rules).isEmpty())
        assertTrue(triggered(zeroLimit, rules).isEmpty())
    }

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
