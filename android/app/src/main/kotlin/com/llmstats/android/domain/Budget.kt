package com.llmstats.android.domain

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/**
 * A user-defined monthly spending budget for one provider.
 *
 * Persisted client-side in [com.llmstats.android.data.SettingsStore] and synced
 * with the server (`GET/POST/DELETE /api/v1/budgets`). The local copy keeps the
 * app usable when the server is older or temporarily unreachable.
 */
@Serializable
data class BudgetConfig(
    val id: String,
    val provider: String,
    val amount: Double,
    val currency: String = "USD",
)

/** Server contract of one stored budget (`/api/v1/budgets`). */
@Serializable
data class Budget(
    val id: String = "",
    val provider: String = "",
    val amount: Double = 0.0,
    val currency: String = "USD",
    @SerialName("start_balance") val startBalance: Double? = null,
    @SerialName("created_at") val createdAt: Long = 0L,
)

internal fun Budget.toConfig(): BudgetConfig = BudgetConfig(
    id = id,
    provider = provider,
    amount = amount,
    currency = currency.ifBlank { "USD" },
)

internal fun BudgetConfig.toServerBudget(startBalance: Double? = null): Budget = Budget(
    id = id,
    provider = provider,
    amount = amount,
    currency = currency,
    startBalance = startBalance,
    createdAt = 0L,
)
