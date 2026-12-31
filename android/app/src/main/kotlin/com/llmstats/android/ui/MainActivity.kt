package com.llmstats.android.ui

import android.content.Intent
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import com.llmstats.android.BuildConfig
import com.llmstats.android.data.ApiClient
import com.llmstats.android.domain.BadgeMode
import com.llmstats.android.domain.ThemeMode
import com.llmstats.android.container
import com.llmstats.android.sync.SyncScheduler
import com.llmstats.android.theme.LlmStatsTheme
import com.llmstats.android.ui.settings.SettingsScreen
import com.llmstats.android.ui.status.StatusScreen
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

private sealed interface ServerCheck {
    data object Checking : ServerCheck
    data object Allowed : ServerCheck
    data class UpdateRequired(val version: String?) : ServerCheck
}

class MainActivity : ComponentActivity() {

    private val navigation = mutableStateOf<NotificationNavigation?>(null)
    private var navigationNonce = 0L

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()

        // Opening the app is an explicit user gesture: sync right away rather than
        // waiting for the next periodic window.
        SyncScheduler.syncNow(applicationContext)

        navigation.value = parseNavigation(intent)
        applyDebugConfiguration(intent)

        setContent {
            val currentNavigation = navigation.value
            val settingsState by applicationContext.container.settings.state.collectAsState()
            val darkTheme = when (settingsState.themeMode) {
                ThemeMode.SYSTEM -> isSystemInDarkTheme()
                ThemeMode.LIGHT -> false
                ThemeMode.DARK -> true
            }
            var serverCheck by remember { mutableStateOf<ServerCheck>(ServerCheck.Checking) }
            LaunchedEffect(Unit) {
                val container = applicationContext.container
                val url = container.settings.current.serverUrl
                val token = container.tokenStore.load().orEmpty()
                serverCheck = if (url.isBlank() || token.isBlank()) {
                    // First run: the setup screen configures the server first.
                    ServerCheck.Allowed
                } else {
                    val serverVersion = withContext(Dispatchers.IO) {
                        ApiClient(url, token).getServerVersion()
                    }
                    if (serverVersion != null && serverVersion.isSupported()) {
                        ServerCheck.Allowed
                    } else {
                        ServerCheck.UpdateRequired(serverVersion?.version)
                    }
                }
            }
            LlmStatsTheme(darkTheme = darkTheme) {
                when (val check = serverCheck) {
                    ServerCheck.Checking -> Box(
                        modifier = Modifier.fillMaxSize(),
                        contentAlignment = Alignment.Center,
                    ) { CircularProgressIndicator() }

                    ServerCheck.Allowed -> AppRoot(
                        repository = applicationContext.container.repository,
                        settings = applicationContext.container.settings,
                        tokenStore = applicationContext.container.tokenStore,
                        navigation = currentNavigation,
                        // Mark the refresh before enqueueing the job: the indicator
                        // must not collapse while WorkManager starts the worker.
                        onRefresh = {
                            applicationContext.container.repository.requestRefresh()
                            SyncScheduler.syncNow(applicationContext)
                        },
                    )

                    is ServerCheck.UpdateRequired -> ServerUpdateDialog(
                        serverVersion = check.version,
                        onDismiss = { finish() },
                    )
                }
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        navigation.value = parseNavigation(intent)
    }

    private fun parseNavigation(intent: Intent?): NotificationNavigation? {
        if (intent == null) return null
        val accountId = intent.getStringExtra(EXTRA_ACCOUNT_ID)
        val openHistory = intent.getBooleanExtra(EXTRA_OPEN_HISTORY, false)
        if (accountId == null && !openHistory) return null
        navigationNonce += 1
        return NotificationNavigation(
            accountId = accountId,
            openHistory = openHistory,
            nonce = navigationNonce,
        )
    }

    /**
     * Test-only configuration entry point, compiled out of release builds.
     *
     * Typing a token into a Compose field over `adb shell input tap` needs screen
     * coordinates, which vary by device, font scale and IME, so it is not a reliable
     * way to drive first run. These extras let a smoke test seed the same values
     * through the same code paths the UI uses.
     *
     * Guarded by `BuildConfig.DEBUG` (R8 removes the branch from a release APK), by
     * the launcher identity (only an adb shell launch may seed configuration; see
     * [isLaunchedFromAdbShell]), and by writing the values where the UI would write
     * them.
     */
    private fun applyDebugConfiguration(intent: Intent?) {
        if (!BuildConfig.DEBUG || intent == null) return
        if (!isLaunchedFromAdbShell()) return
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

    /**
     * True only when this activity was started by the adb shell, which is the sole
     * caller allowed to seed debug configuration.
     *
     * An activity has no IPC caller, so `checkCallingOrSelfPermission(DUMP)` can only
     * ever inspect this app's own uid and therefore always fails; that made the
     * smoke-test seeding path dead code. API 34 added [getLaunchedFromUid], which
     * reports the real launcher's uid, so `am start` from a shell (uid 2000) is now
     * detected exactly and a normal app still cannot point this build at its own
     * server or hand it a token.
     *
     * Below API 34 there is no public API for the launcher uid. The `DUMP` check is
     * kept there as a best-effort documented gate: it still never opens the path to
     * a normal app, but it also never opens it to an adb shell launch, so seeding is
     * unavailable on those releases.
     */
    private fun isLaunchedFromAdbShell(): Boolean =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            getLaunchedFromUid() == ADB_SHELL_UID
        } else {
            checkCallingOrSelfPermission(android.Manifest.permission.DUMP) ==
                android.content.pm.PackageManager.PERMISSION_GRANTED
        }

    companion object {
        const val EXTRA_ACCOUNT_ID = "com.llmstats.android.extra.ACCOUNT_ID"

        /** Open the account's History screen instead of only highlighting it. */
        const val EXTRA_OPEN_HISTORY = "com.llmstats.android.extra.OPEN_HISTORY"

        /** The `shell` user adb commands run as; see [isLaunchedFromAdbShell]. */
        private const val ADB_SHELL_UID = 2000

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
