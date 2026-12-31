package com.llmstats.android.notify

import com.llmstats.android.domain.AccountSummary
import com.llmstats.android.domain.ActiveAlert
import com.llmstats.android.domain.Snapshot
import com.llmstats.android.domain.Summary
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** Server active_alerts are the only source of smart alert notifications. */
class ServerAlertsTest {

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

    private fun serverAlert() = ActiveAlert(
        ruleId = "server-1",
        accountId = "a",
        ruleType = "percent_threshold",
        threshold = 25.0,
        currentValue = 20.0,
        message = "Quota at 20.0% (threshold: 25%)",
    )

    @Test
    fun summaryCarriesServerActiveAlerts() {
        val summary = Summary(
            accounts = listOf(account()),
            activeAlerts = listOf(serverAlert()),
        )

        assertEquals(listOf(serverAlert()), summary.activeAlerts)
    }

    @Test
    fun emptyServerAlertsStayEmptyWithoutLocalEvaluation() {
        val summary = Summary(accounts = listOf(account(remaining = 5.0)))

        assertTrue(summary.activeAlerts.isEmpty())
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
