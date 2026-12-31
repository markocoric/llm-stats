package com.llmstats.android.ui

/**
 * The screens owned by AppRoot's single Scaffold. [History] is always pushed on
 * top of [Status] by an account tap, so it gets the platform back affordance
 * like [Settings] and reconfigured [Setup].
 */
internal enum class Screen {
    Status,
    Settings,
    SettingsBadge,
    SettingsAlerts,
    SettingsAppearance,
    SettingsSync,
    SettingsServer,
    SettingsAbout,
    Setup,
    History,
    AlertRules,
    Budgets,
    Analytics,
    ProviderOrder,
}

/**
 * Explicit back stack for the single-Activity app.
 *
 * Setup is reachable in two different ways: as the first-run screen (nothing is
 * behind it, so system back legitimately finishes the Activity) and as "Change
 * server" from Settings (Settings is behind it, so back must return there). A
 * single `screen` value cannot express that difference, which is why gesture
 * back used to close the app from the reconfigure flow and left no way out of
 * "Connect to your server" other than saving the token again.
 *
 * Pure Kotlin so the navigation rules are unit-testable on the JVM.
 */
internal data class AppBackStack(val screens: List<Screen>) {

    /** Never throws on an unexpected empty stack; Status is the safe fallback. */
    val current: Screen get() = screens.lastOrNull() ?: Screen.Status

    /** False at the root, where back belongs to the system. */
    val canGoBack: Boolean get() = screens.size > 1

    fun push(screen: Screen): AppBackStack = AppBackStack(screens + screen)

    /** `null` at the root: the caller should let the system finish the Activity. */
    fun pop(): AppBackStack? =
        if (canGoBack) AppBackStack(screens.dropLast(1)) else null

    fun root(screen: Screen): AppBackStack = AppBackStack(listOf(screen))

    companion object {
        fun initial(configured: Boolean): AppBackStack =
            AppBackStack(listOf(if (configured) Screen.Status else Screen.Setup))
    }
}
