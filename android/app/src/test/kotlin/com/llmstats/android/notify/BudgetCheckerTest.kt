package com.llmstats.android.notify

import com.llmstats.android.data.SettingsStore
import com.llmstats.android.domain.AccountSummary
import com.llmstats.android.domain.BudgetConfig
import com.llmstats.android.domain.Snapshot
import com.llmstats.android.domain.Summary
import com.llmstats.android.ui.settings.parseBudgetAmount
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Per-provider budget evaluation.
 *
 * Pure JVM because notification posting lives in AlertNotifier; the interesting
 * rules are spend derivation from `limit_total`, skipping providers without a
 * limit, and summing multiple accounts of the same provider.
 */
class BudgetCheckerTest {

    private fun account(
        id: String = "acc",
        provider: String = "mistral",
        remaining: Double? = 47.7,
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
    ) = BudgetConfig(
        id = id,
        provider = provider,
        amount = amount,
        currency = currency,
    )

    @Test
    fun exceededBudgetProducesAlertForMistralLimitTotal() {
        val summary = Summary(accounts = listOf(account(remaining = 47.7, limit = 100.0)))
        val alerts = BudgetChecker.checkBudgets(summary, listOf(budget(amount = 50.0)))

        val alert = alerts.single()
        assertEquals("mistral", alert.provider)
        assertEquals(52.3, alert.spent, 0.0001)
        assertEquals(50.0, alert.budget, 0.0001)
        assertEquals("USD", alert.currency)
    }

    @Test
    fun spendBelowBudgetDoesNotAlert() {
        val summary = Summary(accounts = listOf(account(remaining = 90.0, limit = 100.0)))

        assertTrue(BudgetChecker.checkBudgets(summary, listOf(budget(amount = 50.0))).isEmpty())
    }

    @Test
    fun spendAtExactBudgetCountsAsExceeded() {
        val summary = Summary(accounts = listOf(account(remaining = 50.0, limit = 100.0)))

        assertEquals(1, BudgetChecker.checkBudgets(summary, listOf(budget(amount = 50.0))).size)
    }

    @Test
    fun paygAccountWithoutLimitTotalIsIgnored() {
        val summary = Summary(
            accounts = listOf(
                account(
                    id = "ds",
                    provider = "deepseek",
                    remaining = 5.0,
                    limit = null,
                ),
            ),
        )

        assertNull(BudgetChecker.spentForProvider(summary, "deepseek"))
        assertTrue(
            BudgetChecker.checkBudgets(summary, listOf(budget(provider = "deepseek"))).isEmpty(),
        )
    }

    @Test
    fun spendsAcrossAccountsOfSameProviderAreSummed() {
        val summary = Summary(
            accounts = listOf(
                account(id = "m1", provider = "mistral", remaining = 70.0, limit = 100.0),
                account(id = "m2", provider = "mistral", remaining = 60.0, limit = 100.0),
            ),
        )

        assertEquals(70.0, BudgetChecker.spentForProvider(summary, "mistral") ?: 0.0, 0.0001)
        val alert = BudgetChecker.checkBudgets(summary, listOf(budget(amount = 50.0))).single()
        assertEquals(70.0, alert.spent, 0.0001)
    }

    @Test
    fun failedOrDisabledAccountsDoNotContributeSpend() {
        val summary = Summary(
            accounts = listOf(
                account(id = "ok", remaining = 80.0, limit = 100.0),
                account(id = "err", remaining = 0.0, limit = 100.0, status = "error"),
                account(id = "off", remaining = 0.0, limit = 100.0, enabled = false),
            ),
        )

        assertEquals(20.0, BudgetChecker.spentForProvider(summary, "mistral") ?: 0.0, 0.0001)
        assertTrue(BudgetChecker.checkBudgets(summary, listOf(budget(amount = 50.0))).isEmpty())
    }

    @Test
    fun onlyExceededProvidersProduceAlerts() {
        val summary = Summary(
            accounts = listOf(
                account(id = "m", provider = "mistral", remaining = 40.0, limit = 100.0),
                account(id = "o", provider = "ollama", remaining = 80.0, limit = 100.0),
            ),
        )
        val budgets = listOf(
            budget(id = "b1", provider = "mistral", amount = 50.0),
            budget(id = "b2", provider = "ollama", amount = 50.0),
        )

        val alerts = BudgetChecker.checkBudgets(summary, budgets)
        assertEquals(listOf("mistral"), alerts.map { it.provider })
        assertEquals(60.0, alerts.single().spent, 0.0001)
    }

    @Test
    fun invalidBudgetAmountIsIgnored() {
        val summary = Summary(accounts = listOf(account(remaining = 0.0, limit = 100.0)))

        assertTrue(BudgetChecker.checkBudgets(summary, listOf(budget(amount = 0.0))).isEmpty())
        assertTrue(BudgetChecker.checkBudgets(summary, listOf(budget(amount = -10.0))).isEmpty())
        assertTrue(
            BudgetChecker.checkBudgets(
                summary,
                listOf(budget(amount = Double.NaN)),
            ).isEmpty(),
        )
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

        store.updateBudget(first.copy(amount = 75.0, currency = "EUR"))
        val updated = store.current.budgets.single()
        assertEquals(75.0, updated.amount, 0.0001)
        assertEquals("EUR", updated.currency)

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
        assertNull(parseBudgetAmount("abc"))
    }
}
