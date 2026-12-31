package com.llmstats.android.data

import com.llmstats.android.domain.AlertRule
import com.llmstats.android.domain.BadgeMode
import com.llmstats.android.domain.BudgetConfig
import com.llmstats.android.domain.ThemeMode
import java.io.File
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json

/**
 * How the periodic sync interval adapts to battery level and quota stability.
 *
 * [DISABLED] keeps the user-selected interval; the other modes only ever lengthen
 * or shorten the base interval within what WorkManager can schedule.
 */
@Serializable
enum class SmartRefreshMode {
    /** Fixed interval chosen by the user. */
    DISABLED,

    /** Use a longer interval when the battery is low. */
    BATTERY_FRIENDLY,

    /** Adapt to how quickly the quota changes, and slow down on low battery. */
    ADAPTIVE,
}

/**
 * User preferences, persisted as plain JSON in app-private storage.
 *
 * Deliberately not `DataStore`: the settings are a handful of primitives that are
 * always read as a group, and one immutable file keeps the worker and the tile
 * reading the same snapshot without coordinating streams.
 *
 * The server token is *not* stored here — see [TokenStore].
 */
class SettingsStore(
    private val file: File,
    private val json: Json = Json { ignoreUnknownKeys = true; prettyPrint = true },
) {

    @Serializable
    data class Settings(
        val serverUrl: String = "",
        /** Base URL of the local Ollama instance, e.g. http://192.168.1.50:11434. */
        val localOllamaUrl: String = "",
        val badgeMode: String = BadgeMode.TOTAL.storageKey,
        /** Colour scheme preference; see [ThemeMode]. */
        val themeMode: ThemeMode = ThemeMode.SYSTEM,
        val preferredProvider: String = "",
        val preferredAccountId: String = "",
        val intervalMinutes: Int = DEFAULT_INTERVAL_MINUTES,
        /** Adaptive refresh strategy; see [SmartRefreshMode]. */
        val smartRefreshMode: SmartRefreshMode = SmartRefreshMode.DISABLED,
        val alertsEnabled: Boolean = true,
        /**
         * Re-post the badge when the user swipes it away.
         *
         * On by default: since Android 14 an ongoing notification is swipeable on an
         * unlocked device and the only supported way to keep the number permanently
         * visible is a delete intent that reposts it. [com.llmstats.android.domain.PinPolicy]
         * caps how many rapid dismissals are fought before the app gives up until the
         * next sync, so this cannot become an endless loop.
         */
        val repinAfterDismissal: Boolean = true,
        /** Dismissals counted inside the current burst window. */
        val dismissalCount: Int = 0,
        /** Epoch second of the previous dismissal, used to detect a burst. */
        val lastDismissalAtEpochSecond: Long = 0,
        /**
         * Interval the periodic worker was last scheduled with. Compared against
         * [intervalMinutes] so a schedule is only replaced when it actually
         * changed — replacing it resets the timer and would push each next run
         * forward on every app launch.
         */
        val appliedIntervalMinutes: Int = 0,
        /** Smart alert rules, one flat list keyed by [AlertRule.accountId]. */
        val alertRules: List<AlertRule> = emptyList(),
        /** Per-provider spending budgets, one entry per configured provider. */
        val budgets: List<BudgetConfig> = emptyList(),
        /** Manual provider order; empty means the factory order from [ProviderCatalog]. */
        val customProviderOrder: List<String> = emptyList(),
    )

    val mode: BadgeMode get() = BadgeMode.fromStorageKey(current.badgeMode)

    private val mutable = MutableStateFlow(load())
    val state: StateFlow<Settings> = mutable.asStateFlow()

    var current: Settings = mutable.value
        private set

    private fun load(): Settings = try {
        if (file.isFile) json.decodeFromString(Settings.serializer(), file.readText())
        else Settings()
    } catch (_: Exception) {
        // A corrupt settings file must not brick the app; fall back to defaults
        // and let the next write repair it.
        Settings()
    }

    fun update(transform: (Settings) -> Settings) {
        val next = transform(current)
        current = next
        mutable.value = next
        runCatching {
            file.parentFile?.mkdirs()
            file.writeText(json.encodeToString(Settings.serializer(), next))
        }
    }

    fun addAlertRule(rule: AlertRule) {
        update { settings ->
            if (settings.alertRules.any { it.id == rule.id }) settings
            else settings.copy(alertRules = settings.alertRules + rule)
        }
    }

    fun removeAlertRule(ruleId: String) {
        update { settings ->
            settings.copy(alertRules = settings.alertRules.filterNot { it.id == ruleId })
        }
    }

    fun updateAlertRule(rule: AlertRule) {
        update { settings ->
            settings.copy(
                alertRules = settings.alertRules.map { if (it.id == rule.id) rule else it },
            )
        }
    }

    fun addBudget(budget: BudgetConfig) {
        update { settings ->
            if (settings.budgets.any { it.id == budget.id }) settings
            else settings.copy(budgets = settings.budgets + budget)
        }
    }

    fun removeBudget(budgetId: String) {
        update { settings ->
            settings.copy(budgets = settings.budgets.filterNot { it.id == budgetId })
        }
    }

    fun updateBudget(budget: BudgetConfig) {
        update { settings ->
            settings.copy(
                budgets = settings.budgets.map { if (it.id == budget.id) budget else it },
            )
        }
    }

    /** Replaces the local cache with the budgets returned by the server. */
    fun replaceBudgets(budgets: List<BudgetConfig>) {
        update { settings -> settings.copy(budgets = budgets) }
    }

    fun setCustomProviderOrder(order: List<String>) {
        update { it.copy(customProviderOrder = order) }
    }

    fun resetProviderOrder() {
        update { it.copy(customProviderOrder = emptyList()) }
    }

    /** Interval the scheduler applies, clamped to what WorkManager accepts. */
    val intervalMinutes: Int
        get() = current.intervalMinutes.coerceIn(MIN_INTERVAL_MINUTES, MAX_INTERVAL_MINUTES)

    companion object {
        /** WorkManager's periodic floor; anything below is silently raised. */
        const val MIN_INTERVAL_MINUTES = 15
        const val MAX_INTERVAL_MINUTES = 24 * 60
        const val DEFAULT_INTERVAL_MINUTES = 15

        val allowedIntervals: List<Int> = listOf(15, 30, 60)
    }
}
