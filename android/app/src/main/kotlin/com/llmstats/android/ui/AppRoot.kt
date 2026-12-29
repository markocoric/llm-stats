package com.llmstats.android.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.llmstats.android.data.HistoryLoader
import com.llmstats.android.data.SettingsStore
import com.llmstats.android.data.SummaryRepository
import com.llmstats.android.data.TokenStore
import com.llmstats.android.data.summaryOrNull
import com.llmstats.android.domain.AccountSummary
import com.llmstats.android.ui.history.HistoryScreen
import com.llmstats.android.ui.settings.AlertRulesScreen
import com.llmstats.android.ui.settings.BudgetScreen
import com.llmstats.android.ui.settings.SettingsScreen
import com.llmstats.android.ui.setup.SetupScreen
import com.llmstats.android.ui.status.StatusScreen

/**
 * One [Scaffold] owns the whole app.
 *
 * Earlier, Settings and Setup were rendered as bare `Column`s outside the
 * Scaffold. With edge-to-edge enabled that meant no status-bar or navigation-bar
 * insets and no TopAppBar: the first row sat under the status bar and the bottom
 * of the list under the gesture bar. Every screen now receives Scaffold's
 * `contentPadding`.
 *
 * Navigation is an explicit [AppBackStack] rather than a single screen value:
 * "Change server" opens Setup on top of Settings, so the platform back
 * affordance (arrow + [BackHandler]) must return to Settings instead of
 * finishing the Activity. Setup reached on first run has nothing behind it and
 * deliberately keeps no back arrow.
 */
/**
 * A deep-link request carried by the Activity intent, refreshed on every
 * `onNewIntent` so tapping a notification while the app is open still navigates.
 * [nonce] makes each tap distinct even when it targets the same account.
 */
data class NotificationNavigation(
    val accountId: String?,
    val openHistory: Boolean,
    val nonce: Long,
)

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AppRoot(
    repository: SummaryRepository,
    settings: SettingsStore,
    tokenStore: TokenStore,
    navigation: NotificationNavigation?,
    onRefresh: () -> Unit,
) {
    val state by repository.state.collectAsState()
    // The pull indicator follows the repository's in-flight (or just requested)
    // fetch, not the tap: the refresh is a WorkManager job, so this is the only
    // honest signal.
    val refreshing by repository.refreshing.collectAsState()
    var backStack by remember {
        mutableStateOf(AppBackStack.initial(settings.current.serverUrl.isNotBlank()))
    }
    // The account whose history is on screen. Kept here (not inside HistoryScreen)
    // so a back navigation cannot strand the selected account, and so the title
    // bar can show its label.
    var historyAccount by remember { mutableStateOf<AccountSummary?>(null) }
    var handledNavigation by remember { mutableStateOf<Long?>(null) }
    val historyLoader = remember { HistoryLoader(settings, tokenStore) }
    val screen = backStack.current

    // Notification taps open the target account's History screen once the
    // summary containing that account is available. Waiting for a non-null
    // summary keeps a cold start on the initial loading state from dropping the
    // request.
    LaunchedEffect(navigation, state) {
        val request = navigation ?: return@LaunchedEffect
        if (request.nonce == handledNavigation) return@LaunchedEffect
        if (!request.openHistory) {
            handledNavigation = request.nonce
            return@LaunchedEffect
        }
        val summary = state.summaryOrNull ?: return@LaunchedEffect
        val accountId = request.accountId
        if (accountId != null) {
            val account = summary.accounts.firstOrNull { it.id == accountId }
            if (account != null) {
                historyAccount = account
                if (backStack.current != Screen.History) {
                    backStack = backStack.push(Screen.History)
                }
            }
        }
        handledNavigation = request.nonce
    }

    fun goBack() {
        backStack.pop()?.let { backStack = it }
    }

    BackHandler(enabled = backStack.canGoBack) { goBack() }

    val backIcon: @Composable () -> Unit = {
        IconButton(onClick = { goBack() }) {
            Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "Back")
        }
    }

    Scaffold(
        topBar = {
            when (screen) {
                Screen.Status -> TopAppBar(
                    title = { Text("LLM Stats") },
                    actions = {
                        IconButton(onClick = { backStack = backStack.push(Screen.Settings) }) {
                            Icon(Icons.Filled.Settings, contentDescription = "Settings")
                        }
                    },
                )

                Screen.Settings -> TopAppBar(
                    title = { Text("Settings") },
                    navigationIcon = backIcon,
                )

                Screen.Setup -> TopAppBar(
                    title = { Text("Connect to your server") },
                    // First-run setup has nothing to return to; reconfigure does.
                    navigationIcon = { if (backStack.canGoBack) backIcon() },
                )

                Screen.History -> TopAppBar(
                    title = { Text(historyAccount?.label ?: "History") },
                    // History is always pushed on top of Status, so it always has
                    // a back destination: arrow + system gesture via goBack().
                    navigationIcon = backIcon,
                )

                Screen.AlertRules -> TopAppBar(
                    title = { Text("Smart alerts") },
                    navigationIcon = backIcon,
                )

                Screen.Budgets -> TopAppBar(
                    title = { Text("Budgets") },
                    navigationIcon = backIcon,
                )
            }
        },
    ) { padding ->
        when (screen) {
            Screen.Setup -> SetupScreen(
                modifier = Modifier.padding(padding),
                settings = settings,
                tokenStore = tokenStore,
                isReconfigure = backStack.canGoBack,
                onDone = {
                    backStack = backStack.pop() ?: backStack.root(Screen.Status)
                },
            )

            Screen.Settings -> SettingsScreen(
                modifier = Modifier.padding(padding),
                repository = repository,
                settings = settings,
                onReconfigure = { backStack = backStack.push(Screen.Setup) },
                onOpenAlerts = { backStack = backStack.push(Screen.AlertRules) },
                onOpenBudgets = { backStack = backStack.push(Screen.Budgets) },
            )

            Screen.AlertRules -> AlertRulesScreen(
                modifier = Modifier.padding(padding),
                repository = repository,
                settings = settings,
            )

            Screen.Budgets -> BudgetScreen(
                modifier = Modifier.padding(padding),
                repository = repository,
                settings = settings,
            )

            Screen.History -> {
                val account = historyAccount
                if (account == null) {
                    // Defensive only: the stack is not saved across process death,
                    // so History can never be current without a selected account.
                    Text(
                        text = "Open an account from Status to see its history.",
                        modifier = Modifier.padding(padding).padding(16.dp),
                    )
                } else {
                    HistoryScreen(
                        modifier = Modifier.padding(padding),
                        account = account,
                        loader = historyLoader,
                    )
                }
            }

            Screen.Status -> Column(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(padding)
                    .padding(horizontal = 16.dp),
            ) {
                StatusScreen(
                    state = state,
                    settings = settings,
                    focusAccountId = navigation?.accountId,
                    isRefreshing = refreshing,
                    onRefresh = onRefresh,
                    onAccountClick = { account ->
                        historyAccount = account
                        backStack = backStack.push(Screen.History)
                    },
                )

                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(vertical = 12.dp),
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Button(onClick = onRefresh) { Text("Refresh now") }
                    OutlinedButton(
                        onClick = { backStack = backStack.push(Screen.Settings) },
                    ) { Text("Settings") }
                }

                Text(
                    text = "Provider keys stay on the server; this app only reads it.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(bottom = 24.dp),
                )
            }
        }
    }
}
