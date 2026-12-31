package com.llmstats.android.notify

import com.llmstats.android.domain.AccountSummary
import com.llmstats.android.domain.ActiveAlert
import com.llmstats.android.domain.AlertRule
import com.llmstats.android.domain.AlertType
import com.llmstats.android.domain.Snapshot
import com.llmstats.android.domain.Summary
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** Server active_alerts take priority; empty/absent falls back to local rules. */
class ServerAlertsTest {

    private val now = 1_800_000_000_000L

    private fun account(remaining: Double = 20.0) = AccountSummary(
        id = "a",
        label = "Ollama",
        provider = "ollama",
        enabled = true,
        latest = Snapshot(
            status = "ok",
            unit = "PERCENT",
            remaining = remaining,
            limitTotal = 100.0,
        ),
    )

    private fun localRule() = AlertRule(
        id = "local-1",
        accountId = "a",
        type = AlertType.PERCENT_THRESHOLD,
        threshold = 25.0,
    )

    private fun serverAlert() = ActiveAlert(
        ruleId = "server-1",
        accountId = "a",
        ruleType = "percent_threshold",
        threshold = 25.0,
        currentValue = 20.0,
        message = "Quota at 20.0% (threshold: 25%)",
    )

    @Test
    fun serverAlertsAreUsedWhenPresentAndLocalEvaluationIsSkipped() {
        val summary = Summary(
            accounts = listOf(account()),
            activeAlerts = listOf(serverAlert()),
        )

        val evaluation = QuotaNotifier.evaluateAlerts(summary, listOf(localRule()), now)

        assertEquals(listOf(serverAlert()), evaluation.serverAlerts)
        assertTrue(evaluation.localAlerts.isEmpty())
    }

    @Test
    fun missingOrEmptyServerAlertsFallBackToLocalRules() {
        val legacySummary = Summary(accounts = listOf(account()))

        val evaluation = QuotaNotifier.evaluateAlerts(legacySummary, listOf(localRule()), now)

        assertTrue(evaluation.serverAlerts.isEmpty())
        assertEquals(1, evaluation.localAlerts.size)
        assertEquals("local-1", evaluation.localAlerts.single().rule.id)
        assertEquals(now, evaluation.localAlerts.single().rule.lastTriggeredAt)
    }

    @Test
    fun serverAlertModelDecodesSnakeCasePayload() {
        val decoded = kotlinx.serialization.json.Json { ignoreUnknownKeys = true }
            .decodeFromString(
                ActiveAlert.serializer(),
                """
                {
                  "rule_id": "r1",
                  "account_id": "a",
                  "rule_type": "quota_exhausted",
                  "threshold": 0.0,
                  "current_value": 0.0,
                  "message": "Quota exhausted"
                }
                """.trimIndent(),
            )

        assertEquals("r1", decoded.ruleId)
        assertEquals("a", decoded.accountId)
        assertEquals("quota_exhausted", decoded.ruleType)
        assertEquals("Quota exhausted", decoded.message)
    }
}
