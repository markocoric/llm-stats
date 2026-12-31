package com.llmstats.android.notify

import com.llmstats.android.data.SettingsStore
import com.llmstats.android.domain.AccountSummary
import com.llmstats.android.domain.AlertType
import com.llmstats.android.domain.BudgetConfig
import com.llmstats.android.domain.Snapshot
import com.llmstats.android.domain.Summary
import com.llmstats.android.ui.settings.alertRuleId
import com.llmstats.android.ui.settings.parseBudgetAmount
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Budget spend derivation and exceeded-budget evaluation.
 *
 * Pure JVM: [BudgetChecker] keeps the interesting rules (limit-based spend,
 * enabled-account filtering, currency passthrough) free of Android types.
 */
class BudgetCheckerTest {

    private fun account(
        id: String = "acc",
        provider: String = "mistral",
        remaining: Double? = 60.0,
        limit: Double? = 100.0,
        unit: String = "USD",
        status: String = "ok",
        enabled: Boolean = true,
    ) = AccountSummary(
        id = id,
        label = id,
        provider = provider,
        enabled = enabled,
        latest = Snapshot(
            status = status,
            unit = unit,
            remaining = remaining,
            limitTotal = limit,
        ),
    )

    private fun budget(
        id: String = "b",
        provider: String = "mistral",
        amount: Double = 50.0,
        currency: String = "USD",
    ) = BudgetConfig(id = id, provider = provider, amount = amount, currency = currency)

    @Test
    fun spentForProviderSumsLimitBasedSpendAcrossEnabledAccounts() {
        val summary = Summary(
            accounts = listOf(
                account(id = "a1", remaining = 60.0, limit = 100.0),
                account(id = "a2", remaining = 10.0, limit = 50.0),
                // Disabled, errored and limit-less accounts contribute nothing.
                account(id = "a3", remaining = 0.0, limit = 100.0, enabled = false),
                account(id = "a4", remaining = 0.0, limit = 100.0, status = "error"),
                account(id = "a5", remaining = 0.0, limit = null),
                account(id = "a6", provider = "ollama", remaining = 0.0, limit = 100.0),
            ),
        )

        assertEquals(80.0, BudgetChecker.spentForProvider(summary, "mistral") ?: -1.0, 0.0001)
    }

    @Test
    fun spentForProviderReturnsNullWithoutUsableReading() {
        val payg = Summary(
            accounts = listOf(account(provider = "deepseek", remaining = 10.0, limit = null)),
        )
        val failed = Summary(
            accounts = listOf(account(remaining = 10.0, limit = 100.0, status = "error")),
        )
        val noAccounts = Summary(accounts = emptyList())

        assertNull(BudgetChecker.spentForProvider(payg, "deepseek"))
        assertNull(BudgetChecker.spentForProvider(failed, "mistral"))
        assertNull(BudgetChecker.spentForProvider(noAccounts, "mistral"))
    }

    @Test
    fun spentForProviderClampsAtZeroWhenBalanceGrows() {
        val summary = Summary(
            accounts = listOf(account(remaining = 120.0, limit = 100.0)),
        )

        assertEquals(0.0, BudgetChecker.spentForProvider(summary, "mistral") ?: -1.0, 0.0001)
    }

    @Test
    fun checkBudgetsReturnsOnlyServerAlerts() {
        val serverAlert = com.llmstats.android.domain.BudgetAlert(
            budgetId = "server-budget",
            provider = "mistral",
            amount = 50.0,
            spent = 60.0,
            currency = "USD",
            message = "mistral budget exceeded: 60.00 / 50.00 USD",
        )
        val summary = Summary(
            accounts = listOf(account(remaining = 50.0, limit = 100.0)),
            budgetAlerts = listOf(serverAlert),
        )

        assertEquals(listOf(serverAlert), BudgetChecker.checkBudgets(summary))
    }

    @Test
    fun checkBudgetsDoesNotEvaluateLocalBudgets() {
        val summary = Summary(
            accounts = listOf(account(remaining = 50.0, limit = 100.0)),
        )

        assertTrue(BudgetChecker.checkBudgets(summary).isEmpty())
    }

    @Test
    fun budgetAlertRuleIdIsStable() {
        assertEquals("acc:budget:0", alertRuleId("acc", AlertType.BUDGET_EXCEEDED, 0.0))
    }

    @Test
    fun settingsStoreAddsUpdatesAndRemovesBudgets() {
        val dir = File.createTempFile("settings-budgets", "").apply { delete(); mkdirs() }
        val store = SettingsStore(File(dir, "settings.json"))
        val first = budget(id = "b1", amount = 50.0)

        store.addBudget(first)
        assertEquals(listOf(first), store.current.budgets)

        // Adding the same id again must not duplicate it.
        store.addBudget(first)
        assertEquals(1, store.current.budgets.size)

        store.updateBudget(first.copy(amount = 75.0))
        val updated = store.current.budgets.single()
        assertEquals(75.0, updated.amount, 0.0001)

        // Reloading from disk preserves the budgets.
        val reopened = SettingsStore(File(dir, "settings.json"))
        assertEquals(1, reopened.current.budgets.size)
        assertEquals(75.0, reopened.current.budgets.single().amount, 0.0001)

        store.removeBudget("b1")
        assertTrue(store.current.budgets.isEmpty())
    }

    @Test
    fun amountParsingAcceptsPositiveNumbersAndRejectsOthers() {
        assertEquals(50.0, parseBudgetAmount("50") ?: 0.0, 0.0001)
        assertEquals(12.5, parseBudgetAmount(" 12,5 ") ?: 0.0, 0.0001)
        assertNull(parseBudgetAmount(""))
        assertNull(parseBudgetAmount("0"))
        assertNull(parseBudgetAmount("-5"))
        assertNull(parseBudgetAmount("NaN"))
        assertFalse(parseBudgetAmount("abc") != null)
    }
}
