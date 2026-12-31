package com.llmstats.android.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import com.llmstats.android.R
import com.llmstats.android.data.AnalyticsLoader
import com.llmstats.android.data.HistoryLoader
import com.llmstats.android.data.SettingsStore
import com.llmstats.android.data.SummaryRepository
import com.llmstats.android.data.TokenStore
import com.llmstats.android.data.summaryOrNull
import com.llmstats.android.domain.AccountSummary
import com.llmstats.android.ui.analytics.AnalyticsScreen
import com.llmstats.android.ui.history.HistoryScreen
import com.llmstats.android.ui.settings.AlertRulesScreen
import com.llmstats.android.ui.settings.BudgetScreen
import com.llmstats.android.ui.settings.ProviderOrderScreen
import com.llmstats.android.ui.settings.SettingsAboutScreen
import com.llmstats.android.ui.settings.SettingsAlertsScreen
import com.llmstats.android.ui.settings.SettingsAppearanceScreen
import com.llmstats.android.ui.settings.SettingsBadgeScreen
import com.llmstats.android.ui.settings.SettingsScreen
import com.llmstats.android.ui.settings.SettingsServerScreen
import com.llmstats.android.ui.settings.SettingsSyncScreen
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
    val settingsState by settings.state.collectAsState()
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
    val analyticsLoader = remember { AnalyticsLoader(settings, tokenStore) }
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
            Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = stringResource(R.string.back))
        }
    }

    Scaffold(
        topBar = {
            when (screen) {
                Screen.Status -> TopAppBar(
                    title = { Text(stringResource(R.string.app_name)) },
                    actions = {
                        IconButton(onClick = { backStack = backStack.push(Screen.Settings) }) {
                            Icon(Icons.Filled.Settings, contentDescription = stringResource(R.string.settings))
                        }
                    },
                )

                Screen.Settings -> TopAppBar(
                    title = { Text(stringResource(R.string.settings)) },
                    navigationIcon = backIcon,
                )

                Screen.SettingsBadge -> TopAppBar(
                    title = { Text(stringResource(R.string.settings_section_badge)) },
                    navigationIcon = backIcon,
                )

                Screen.SettingsAlerts -> TopAppBar(
                    title = { Text(stringResource(R.string.settings_category_alerts_budgets)) },
                    navigationIcon = backIcon,
                )

                Screen.SettingsAppearance -> TopAppBar(
                    title = { Text(stringResource(R.string.settings_category_appearance_language)) },
                    navigationIcon = backIcon,
                )

                Screen.SettingsSync -> TopAppBar(
                    title = { Text(stringResource(R.string.settings_sync_data)) },
                    navigationIcon = backIcon,
                )

                Screen.SettingsServer -> TopAppBar(
                    title = { Text(stringResource(R.string.settings_category_server_accounts)) },
                    navigationIcon = backIcon,
                )

                Screen.SettingsAbout -> TopAppBar(
                    title = { Text(stringResource(R.string.about)) },
                    navigationIcon = backIcon,
                )

                Screen.Setup -> TopAppBar(
                    title = { Text(stringResource(R.string.setup_title)) },
                    // First-run setup has nothing to return to; reconfigure does.
                    navigationIcon = { if (backStack.canGoBack) backIcon() },
                )

                Screen.History -> TopAppBar(
                    title = { Text(historyAccount?.label ?: stringResource(R.string.history_title)) },
                    // History is always pushed on top of Status, so it always has
                    // a back destination: arrow + system gesture via goBack().
                    navigationIcon = backIcon,
                )

                Screen.AlertRules -> TopAppBar(
                    title = { Text(stringResource(R.string.alert_rules_title)) },
                    navigationIcon = backIcon,
                )

                Screen.Budgets -> TopAppBar(
                    title = { Text(stringResource(R.string.budgets_title)) },
                    navigationIcon = backIcon,
                )

                Screen.Analytics -> TopAppBar(
                    title = { Text(stringResource(R.string.analytics_title)) },
                    navigationIcon = backIcon,
                )

                Screen.ProviderOrder -> TopAppBar(
                    title = { Text(stringResource(R.string.provider_order_title)) },
                    navigationIcon = backIcon,
                    actions = {
                        TextButton(
                            onClick = { settings.resetProviderOrder() },
                            enabled = settingsState.customProviderOrder.isNotEmpty(),
                        ) {
                            Text(stringResource(R.string.provider_order_reset))
                        }
                    },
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
                onOpenBadge = { backStack = backStack.push(Screen.SettingsBadge) },
                onOpenAlertsSection = { backStack = backStack.push(Screen.SettingsAlerts) },
                onOpenAppearance = { backStack = backStack.push(Screen.SettingsAppearance) },
                onOpenSync = { backStack = backStack.push(Screen.SettingsSync) },
                onOpenServer = { backStack = backStack.push(Screen.SettingsServer) },
                onOpenAbout = { backStack = backStack.push(Screen.SettingsAbout) },
            )

            Screen.SettingsBadge -> SettingsBadgeScreen(
                modifier = Modifier.padding(padding),
                repository = repository,
                settings = settings,
            )

            Screen.SettingsAlerts -> SettingsAlertsScreen(
                modifier = Modifier.padding(padding),
                settings = settings,
                onOpenAlertRules = { backStack = backStack.push(Screen.AlertRules) },
                onOpenBudgets = { backStack = backStack.push(Screen.Budgets) },
            )

            Screen.SettingsAppearance -> SettingsAppearanceScreen(
                modifier = Modifier.padding(padding),
                settings = settings,
                onOpenProviderOrder = { backStack = backStack.push(Screen.ProviderOrder) },
            )

            Screen.SettingsSync -> SettingsSyncScreen(
                modifier = Modifier.padding(padding),
                repository = repository,
                settings = settings,
                tokenStore = tokenStore,
            )

            Screen.SettingsServer -> SettingsServerScreen(
                modifier = Modifier.padding(padding),
                repository = repository,
                settings = settings,
                tokenStore = tokenStore,
                onReconfigure = { backStack = backStack.push(Screen.Setup) },
            )

            Screen.SettingsAbout -> SettingsAboutScreen(
                modifier = Modifier.padding(padding),
            )

            Screen.ProviderOrder -> ProviderOrderScreen(
                modifier = Modifier.padding(padding),
                settings = settings,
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

            Screen.Analytics -> AnalyticsScreen(
                modifier = Modifier.padding(padding),
                loader = analyticsLoader,
            )

            Screen.History -> {
                val account = historyAccount
                if (account == null) {
                    // Defensive only: the stack is not saved across process death,
                    // so History can never be current without a selected account.
                    Text(
                        text = stringResource(R.string.open_account_hint),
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

            Screen.Status -> StatusScreen(
                modifier = Modifier
                    .padding(padding)
                    .padding(horizontal = 16.dp),
                state = state,
                settings = settings,
                focusAccountId = navigation?.accountId,
                isRefreshing = refreshing,
                onRefresh = onRefresh,
                onOpenAnalytics = { backStack = backStack.push(Screen.Analytics) },
                onOpenSettings = { backStack = backStack.push(Screen.Settings) },
                onAccountClick = { account ->
                    historyAccount = account
                    backStack = backStack.push(Screen.History)
                },
            )
        }
    }
}
