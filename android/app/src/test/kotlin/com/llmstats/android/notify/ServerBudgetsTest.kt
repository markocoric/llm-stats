package com.llmstats.android.notify

import com.llmstats.android.domain.AccountSummary
import com.llmstats.android.domain.BudgetAlert
import com.llmstats.android.domain.BudgetConfig
import com.llmstats.android.domain.Snapshot
import com.llmstats.android.domain.Summary
import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** Server budget_alerts take priority; empty/absent falls back to local budgets. */
class ServerBudgetsTest {

    private fun account(remaining: Double = 40.0) = AccountSummary(
        id = "a",
        label = "Mistral",
        provider = "mistral",
        enabled = true,
        latest = Snapshot(
            status = "ok",
            unit = "USD",
            remaining = remaining,
            limitTotal = 100.0,
        ),
    )

    private fun localBudget() = BudgetConfig(
        id = "local-budget",
        provider = "mistral",
        amount = 50.0,
        currency = "USD",
    )

    private fun serverAlert() = BudgetAlert(
        budgetId = "server-budget",
        provider = "mistral",
        amount = 50.0,
        spent = 60.0,
        currency = "USD",
        message = "mistral budget exceeded: 60.00 / 50.00 USD",
    )

    @Test
    fun serverBudgetAlertsAreUsedWhenPresentAndLocalEvaluationIsSkipped() {
        val summary = Summary(
            accounts = listOf(account()),
            budgetAlerts = listOf(serverAlert()),
        )

        val alerts = BudgetChecker.checkBudgets(summary, listOf(localBudget()))

        assertEquals(listOf(serverAlert()), alerts)
    }

    @Test
    fun missingOrEmptyServerBudgetAlertsFallBackToLocalLogic() {
        val legacySummary = Summary(accounts = listOf(account()))

        val alerts = BudgetChecker.checkBudgets(legacySummary, listOf(localBudget()))

        assertEquals(1, alerts.size)
        val alert = alerts.single()
        assertEquals("local-budget", alert.budgetId)
        assertEquals("mistral", alert.provider)
        assertEquals(50.0, alert.amount, 0.0001)
        assertEquals(60.0, alert.spent, 0.0001)
        assertEquals("USD", alert.currency)
        assertTrue(alert.message.contains("mistral budget exceeded"))
    }

    @Test
    fun budgetAlertModelDecodesSnakeCasePayload() {
        val decoded = Json { ignoreUnknownKeys = true }
            .decodeFromString(
                BudgetAlert.serializer(),
                """
                {
                  "budget_id": "b1",
                  "provider": "mistral",
                  "amount": 50.0,
                  "spent": 60.0,
                  "currency": "USD",
                  "message": "mistral budget exceeded: 60.00 / 50.00 USD"
                }
                """.trimIndent(),
            )

        assertEquals("b1", decoded.budgetId)
        assertEquals("mistral", decoded.provider)
        assertEquals(50.0, decoded.amount, 0.0001)
        assertEquals(60.0, decoded.spent, 0.0001)
        assertEquals("USD", decoded.currency)
    }

    @Test
    fun summaryDecodesBudgetAlertsAndDefaultsWhenAbsent() {
        val json = Json { ignoreUnknownKeys = true }
        val withAlerts = json.decodeFromString(
            Summary.serializer(),
            """
            {
              "generated_at": "2026-12-31T09:00:00Z",
              "totals_by_currency": {},
              "has_warnings": false,
              "accounts": [],
              "budget_alerts": [{
                "budget_id": "b1",
                "provider": "mistral",
                "amount": 50.0,
                "spent": 60.0,
                "currency": "USD",
                "message": "mistral budget exceeded: 60.00 / 50.00 USD"
              }]
            }
            """.trimIndent(),
        )
        assertEquals(1, withAlerts.budgetAlerts.size)
        assertEquals("b1", withAlerts.budgetAlerts.single().budgetId)

        val legacy = json.decodeFromString(
            Summary.serializer(),
            """
            {
              "generated_at": "2026-12-31T09:00:00Z",
              "totals_by_currency": {},
              "has_warnings": false,
              "accounts": []
            }
            """.trimIndent(),
        )
        assertTrue(legacy.budgetAlerts.isEmpty())
    }
}
