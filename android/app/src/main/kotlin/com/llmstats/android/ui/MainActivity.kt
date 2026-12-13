package com.llmstats.android.ui

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import com.llmstats.android.BuildConfig
import com.llmstats.android.domain.BadgeMode
import com.llmstats.android.container
import com.llmstats.android.sync.SyncScheduler
import com.llmstats.android.theme.LlmStatsTheme
import com.llmstats.android.ui.settings.SettingsScreen
import com.llmstats.android.ui.status.StatusScreen

class MainActivity : ComponentActivity() {

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()

        // Opening the app is an explicit user gesture: sync right away rather than
        // waiting for the next periodic window.
        SyncScheduler.syncNow(applicationContext)

        val focusAccountId = intent?.getStringExtra(EXTRA_ACCOUNT_ID)
        applyDebugConfiguration(intent)

        setContent {
            LlmStatsTheme {
                AppRoot(
                    repository = applicationContext.container.repository,
                    settings = applicationContext.container.settings,
                    tokenStore = applicationContext.container.tokenStore,
                    initialFocusAccountId = focusAccountId,
                    // Mark the refresh before enqueueing the job: the indicator
                    // must not collapse while WorkManager starts the worker.
                    onRefresh = {
                        applicationContext.container.repository.requestRefresh()
                        SyncScheduler.syncNow(applicationContext)
                    },
                )
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
    }

    /**
     * Test-only configuration entry point, compiled out of release builds.
     *
     * Typing a token into a Compose field over `adb shell input tap` needs screen
     * coordinates, which vary by device, font scale and IME, so it is not a reliable
     * way to drive first run. These extras let a smoke test seed the same values
     * through the same code paths the UI uses.
     *
     * Guarded three ways: `BuildConfig.DEBUG` (R8 removes the branch from a release
     * APK), the caller must hold `android.permission.DUMP` (an adb shell user does, a
     * normal app does not), and the values are written where the UI would write them.
     */
    private fun applyDebugConfiguration(intent: Intent?) {
        if (!BuildConfig.DEBUG || intent == null) return
        // Enforce the documented DUMP gate: only adb shell (which holds DUMP) can
        // seed debug configuration, so a normal app cannot point this build at its
        // own server or hand it a token.
        val dumps = checkCallingOrSelfPermission(android.Manifest.permission.DUMP)
        if (dumps != android.content.pm.PackageManager.PERMISSION_GRANTED) return
        val url = intent.getStringExtra(EXTRA_DEBUG_SERVER_URL) ?: return
        val token = intent.getStringExtra(EXTRA_DEBUG_TOKEN) ?: return
        if (url.isBlank() || token.isBlank()) return

        val container = applicationContext.container
        container.settings.update { settings ->
            val mode = intent.getStringExtra(EXTRA_DEBUG_BADGE_MODE)
            val accountId = intent.getStringExtra(EXTRA_DEBUG_PREFERRED_ACCOUNT)
            val modeKey = BadgeMode.entries.firstOrNull { it.storageKey == mode }?.storageKey
            settings.copy(
                serverUrl = url.trim().trimEnd('/'),
                badgeMode = modeKey ?: settings.badgeMode,
                preferredAccountId = accountId ?: settings.preferredAccountId,
                // Start each smoke run from a clean pin state.
                dismissalCount = 0,
            )
        }
        container.tokenStore.save(token)
        SyncScheduler.ensurePeriodic(applicationContext)
        SyncScheduler.syncNow(applicationContext)
    }

    companion object {
        const val EXTRA_ACCOUNT_ID = "com.llmstats.android.extra.ACCOUNT_ID"

        /** Debug-only; see [applyDebugConfiguration]. */
        const val EXTRA_DEBUG_SERVER_URL = "com.llmstats.android.extra.DEBUG_SERVER_URL"
        const val EXTRA_DEBUG_TOKEN = "com.llmstats.android.extra.DEBUG_TOKEN"

        /** Debug-only: "total" | "preferredProvider" | "lowestPercent" | "account". */
        const val EXTRA_DEBUG_BADGE_MODE = "com.llmstats.android.extra.DEBUG_BADGE_MODE"

        /** Debug-only: account id to pin when badge mode is "account". */
        const val EXTRA_DEBUG_PREFERRED_ACCOUNT =
            "com.llmstats.android.extra.DEBUG_PREFERRED_ACCOUNT"
    }
}
