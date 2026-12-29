package com.llmstats.android.domain

import kotlinx.serialization.Serializable

/**
 * A user-defined monthly spending budget for one provider.
 *
 * Persisted client-side in [com.llmstats.android.data.SettingsStore], mirroring
 * the way [AlertRule] stays on the device so budgets can be changed without
 * extending the server contract.
 */
@Serializable
data class BudgetConfig(
    val id: String,
    val provider: String,
    val amount: Double,
    val currency: String = "USD",
)
