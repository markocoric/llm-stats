package com.llmstats.android.ui.settings

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.Settings
import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Edit
import androidx.compose.material.icons.filled.Info
import androidx.compose.material.icons.filled.Notifications
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.filled.Star
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.core.app.NotificationManagerCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.llmstats.android.BuildConfig
import com.llmstats.android.R
import com.llmstats.android.data.ApiClient
import com.llmstats.android.data.ExportManager
import com.llmstats.android.data.LocalOllamaSync
import com.llmstats.android.data.SettingsStore
import com.llmstats.android.data.SmartRefreshMode
import com.llmstats.android.data.SummaryRepository
import com.llmstats.android.data.TokenStore
import com.llmstats.android.data.summaryOrNull
import com.llmstats.android.domain.AccountSummary
import com.llmstats.android.domain.Badge
import com.llmstats.android.domain.BadgeMode
import com.llmstats.android.domain.Format
import com.llmstats.android.domain.ProviderCatalog
import com.llmstats.android.domain.ThemeMode
import com.llmstats.android.notify.QuotaNotifier
import com.llmstats.android.sync.SyncScheduler
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * Top-level Android Settings Hub.
 *
 * Follows the platform Settings pattern: a clean single-screen menu of six
 * grouped categories, each displaying a live summary of its current state and
 * opening a focused sub-screen through `AppBackStack`. Actionable system
 * warnings (disabled notifications or battery optimisation) surface at the top
 * only when needed and re-check on resume.
 */
@Composable
fun SettingsScreen(
    modifier: Modifier = Modifier,
    repository: SummaryRepository,
    settings: SettingsStore,
    onOpenBadge: () -> Unit,
    onOpenAlertsSection: () -> Unit,
    onOpenAppearance: () -> Unit,
    onOpenSync: () -> Unit,
    onOpenServer: () -> Unit,
    onOpenAbout: () -> Unit,
) {
    val context = LocalContext.current
    val state by repository.state.collectAsState()
    val current by settings.state.collectAsState()
    val summary = state.summaryOrNull
    val (notificationsEnabled, batteryExempt) = rememberSystemChecks(context)

    val badgeMode = BadgeMode.fromStorageKey(current.badgeMode)
    val badgeValue = previewBadge(badgeMode, current, summary)
    val badgeSummary = buildList {
        val modeLabel = badgeModeTitle(badgeMode)
        add(if (badgeValue != null) "$modeLabel ($badgeValue)" else modeLabel)
        if (current.repinAfterDismissal) add(stringResource(R.string.settings_hub_pinned))
    }.joinToString(" · ")

    val activeRules = current.alertRules.count { it.enabled }
    val activeBudgets = current.budgets.size
    val alertsSummary = buildList {
        add(
            if (current.alertsEnabled) {
                stringResource(R.string.settings_hub_alerts_on)
            } else {
                stringResource(R.string.settings_hub_alerts_off)
            },
        )
        if (activeRules > 0) add(stringResource(R.string.settings_active_rules, activeRules))
        if (activeBudgets > 0) {
            add(pluralStringResource(R.plurals.settings_hub_budgets_count, activeBudgets, activeBudgets))
        }
    }.joinToString(" · ")

    val configuration = LocalConfiguration.current
    val currentLanguage = when (configuration.locales[0].language) {
        "sr" -> stringResource(R.string.language_serbian)
        else -> stringResource(R.string.language_english)
    }
    val appearanceSummary = "${themeModeTitle(current.themeMode)} · $currentLanguage"

    val syncSummary = buildList {
        add(stringResource(R.string.settings_interval_minutes, current.intervalMinutes))
        add(smartRefreshTitle(current.smartRefreshMode))
        if (current.localOllamaUrl.isNotBlank()) {
            add(stringResource(R.string.settings_local_ollama))
        }
    }.joinToString(" · ")

    val serverSummary = current.serverUrl.ifBlank { stringResource(R.string.settings_not_set) }
    val aboutSummary = stringResource(
        R.string.settings_version_summary,
        versionName(),
        BuildConfig.VERSION_CODE,
    )

    LazyColumn(
        modifier = modifier.fillMaxSize(),
        contentPadding = PaddingValues(horizontal = 16.dp, vertical = 14.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        if (!notificationsEnabled) {
            item(key = "warn-notifications") {
                SettingsWarningBanner(
                    title = stringResource(R.string.settings_warn_notifications_title),
                    subtitle = stringResource(R.string.settings_notifications_disabled),
                    actionLabel = stringResource(R.string.settings_fix),
                    isError = true,
                    onClick = { openNotificationSettings(context) },
                )
            }
        }
        if (!batteryExempt) {
            item(key = "warn-battery") {
                SettingsWarningBanner(
                    title = stringResource(R.string.settings_warn_battery_title),
                    subtitle = stringResource(R.string.settings_warn_battery_subtitle),
                    actionLabel = stringResource(R.string.settings_fix),
                    onClick = { openBatterySettings(context) },
                )
            }
        }

        item(key = "primary-categories") {
            SettingsCard {
                SettingsHubRow(
                    icon = Icons.Filled.Star,
                    title = stringResource(R.string.settings_section_badge),
                    summary = badgeSummary,
                    onClick = onOpenBadge,
                )
                SettingsDivider()
                SettingsHubRow(
                    icon = Icons.Filled.Notifications,
                    title = stringResource(R.string.settings_category_alerts_budgets),
                    summary = alertsSummary,
                    onClick = onOpenAlertsSection,
                )
                SettingsDivider()
                SettingsHubRow(
                    icon = Icons.Filled.Edit,
                    title = stringResource(R.string.settings_category_appearance_language),
                    summary = appearanceSummary,
                    onClick = onOpenAppearance,
                )
                SettingsDivider()
                SettingsHubRow(
                    icon = Icons.Filled.Refresh,
                    title = stringResource(R.string.settings_sync_data),
                    summary = syncSummary,
                    onClick = onOpenSync,
                )
                SettingsDivider()
                SettingsHubRow(
                    icon = Icons.Filled.Settings,
                    title = stringResource(R.string.settings_category_server_accounts),
                    summary = serverSummary,
                    onClick = onOpenServer,
                )
            }
        }

        item(key = "about-category") {
            SettingsCard {
                SettingsHubRow(
                    icon = Icons.Filled.Info,
                    title = stringResource(R.string.about),
                    summary = aboutSummary,
                    onClick = onOpenAbout,
                )
            }
        }

        item { Spacer(modifier = Modifier.height(16.dp)) }
    }
}

private enum class BadgeDialog { Mode, Provider, Account }

@Composable
fun SettingsBadgeScreen(
    modifier: Modifier = Modifier,
    repository: SummaryRepository,
    settings: SettingsStore,
) {
    val context = LocalContext.current
    val state by repository.state.collectAsState()
    val current by settings.state.collectAsState()
    val summary = state.summaryOrNull
    val mode = BadgeMode.fromStorageKey(current.badgeMode)
    var dialog by remember { mutableStateOf<BadgeDialog?>(null) }

    LazyColumn(
        modifier = modifier.fillMaxSize(),
        contentPadding = PaddingValues(horizontal = 16.dp, vertical = 14.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        item(key = "badge-card") {
            SettingsCard {
                BadgePreviewRow(
                    badge = previewBadge(mode, current, summary),
                    modeLabel = badgeModeTitle(mode),
                )
                SettingsDivider()
                SettingsActionRow(
                    title = stringResource(R.string.settings_what_to_show),
                    summary = badgeModeTitle(mode),
                    onClick = { dialog = BadgeDialog.Mode },
                    showChevron = true,
                )
                if (mode == BadgeMode.PREFERRED_PROVIDER) {
                    val provider = current.preferredProvider
                    SettingsDivider()
                    SettingsActionRow(
                        title = stringResource(R.string.settings_preferred_provider),
                        summary = if (provider.isBlank()) {
                            stringResource(R.string.none)
                        } else {
                            ProviderCatalog.title(provider)
                        },
                        onClick = { dialog = BadgeDialog.Provider },
                        showChevron = true,
                    )
                }
                if (mode == BadgeMode.ACCOUNT) {
                    val accountId = current.preferredAccountId
                    val label = summary?.accounts?.firstOrNull { it.id == accountId }?.label
                    SettingsDivider()
                    SettingsActionRow(
                        title = stringResource(R.string.settings_preferred_account),
                        summary = label ?: stringResource(R.string.none),
                        onClick = { dialog = BadgeDialog.Account },
                        showChevron = true,
                    )
                }
                SettingsDivider()
                SettingsSwitchRow(
                    title = stringResource(R.string.settings_keep_badge),
                    subtitle = stringResource(R.string.settings_keep_badge_subtitle),
                    checked = current.repinAfterDismissal,
                    onChange = { enabled ->
                        settings.update { it.copy(repinAfterDismissal = enabled) }
                    },
                )
            }
        }
        item { Spacer(modifier = Modifier.height(16.dp)) }
    }

    when (dialog) {
        null -> Unit
        BadgeDialog.Mode -> SingleChoiceDialog(
            title = stringResource(R.string.settings_what_to_show),
            options = BadgeMode.entries.map { it.storageKey to badgeModeTitle(it) },
            selected = mode.storageKey,
            onSelect = { key ->
                settings.update { it.copy(badgeMode = key) }
                repaint(context, repository)
                SyncScheduler.syncNow(context)
            },
            onDismiss = { dialog = null },
        )

        BadgeDialog.Provider -> SingleChoiceDialog(
            title = stringResource(R.string.settings_preferred_provider),
            options = buildList {
                add("" to stringResource(R.string.none))
                summary?.accounts
                    ?.map { it.provider }
                    ?.distinct()
                    ?.sorted()
                    ?.forEach { add(it to ProviderCatalog.title(it)) }
            },
            selected = current.preferredProvider,
            onSelect = { value ->
                settings.update { it.copy(preferredProvider = value) }
                repaint(context, repository)
                SyncScheduler.syncNow(context)
            },
            onDismiss = { dialog = null },
        )

        BadgeDialog.Account -> SingleChoiceDialog(
            title = stringResource(R.string.settings_preferred_account),
            options = buildList {
                add("" to stringResource(R.string.none))
                summary?.accounts?.forEach { add(it.id to it.label) }
            },
            selected = current.preferredAccountId,
            onSelect = { value ->
                settings.update { it.copy(preferredAccountId = value) }
                repaint(context, repository)
                SyncScheduler.syncNow(context)
            },
            onDismiss = { dialog = null },
        )
    }
}

@Composable
fun SettingsAlertsScreen(
    modifier: Modifier = Modifier,
    settings: SettingsStore,
    onOpenAlertRules: () -> Unit,
    onOpenBudgets: () -> Unit,
) {
    val context = LocalContext.current
    val current by settings.state.collectAsState()
    val (notificationsEnabled, batteryExempt) = rememberSystemChecks(context)
    val activeRules = current.alertRules.count { it.enabled }
    val activeBudgets = current.budgets.size

    LazyColumn(
        modifier = modifier.fillMaxSize(),
        contentPadding = PaddingValues(horizontal = 16.dp, vertical = 14.dp),
        verticalArrangement = Arrangement.spacedBy(18.dp),
    ) {
        item(key = "alerts-group") {
            Column {
                SettingsCategoryLabel(stringResource(R.string.settings_group_alerts))
                SettingsCard {
                    SettingsSwitchRow(
                        title = stringResource(R.string.settings_warning_alerts),
                        subtitle = stringResource(R.string.settings_warning_alerts_subtitle),
                        checked = current.alertsEnabled,
                        onChange = { enabled ->
                            settings.update { it.copy(alertsEnabled = enabled) }
                        },
                    )
                    SettingsDivider()
                    SettingsActionRow(
                        title = stringResource(R.string.smart_alerts),
                        summary = if (activeRules == 0) {
                            stringResource(R.string.settings_no_rules)
                        } else {
                            stringResource(R.string.settings_active_rules, activeRules)
                        },
                        onClick = onOpenAlertRules,
                        showChevron = true,
                    )
                }
            }
        }

        item(key = "budgets-group") {
            Column {
                SettingsCategoryLabel(stringResource(R.string.budgets))
                SettingsCard {
                    SettingsActionRow(
                        title = stringResource(R.string.settings_monthly_budgets),
                        summary = if (activeBudgets == 0) {
                            stringResource(R.string.settings_no_budgets)
                        } else {
                            stringResource(R.string.settings_budgets_configured, activeBudgets)
                        },
                        onClick = onOpenBudgets,
                        showChevron = true,
                    )
                }
            }
        }

        item(key = "system-group") {
            Column {
                SettingsCategoryLabel(stringResource(R.string.settings_group_system))
                SettingsCard {
                    SettingsActionRow(
                        title = stringResource(R.string.settings_open_notification_settings),
                        summary = if (notificationsEnabled) {
                            stringResource(R.string.settings_system_notifications_summary)
                        } else {
                            stringResource(R.string.settings_notifications_disabled)
                        },
                        onClick = { openNotificationSettings(context) },
                        showChevron = true,
                        isDestructive = !notificationsEnabled,
                    )
                    SettingsDivider()
                    SettingsActionRow(
                        title = stringResource(R.string.settings_battery_settings),
                        summary = if (batteryExempt) {
                            stringResource(R.string.settings_battery_unrestricted)
                        } else {
                            stringResource(R.string.settings_warn_battery_subtitle)
                        },
                        onClick = { openBatterySettings(context) },
                        showChevron = true,
                    )
                }
                if (!batteryExempt) {
                    SettingsFooterNote(stringResource(R.string.settings_battery_optimisation_info))
                }
            }
        }

        item { Spacer(modifier = Modifier.height(16.dp)) }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SettingsAppearanceScreen(
    modifier: Modifier = Modifier,
    settings: SettingsStore,
    onOpenProviderOrder: () -> Unit,
) {
    val context = LocalContext.current
    val current by settings.state.collectAsState()
    val configuration = LocalConfiguration.current
    val currentLanguage = when (configuration.locales[0].language) {
        "sr" -> stringResource(R.string.language_serbian)
        else -> stringResource(R.string.language_english)
    }

    LazyColumn(
        modifier = modifier.fillMaxSize(),
        contentPadding = PaddingValues(horizontal = 16.dp, vertical = 14.dp),
        verticalArrangement = Arrangement.spacedBy(18.dp),
    ) {
        item(key = "theme-group") {
            Column {
                SettingsCategoryLabel(stringResource(R.string.settings_theme))
                SettingsCard {
                    Column(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(16.dp),
                        verticalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        SingleChoiceSegmentedButtonRow(modifier = Modifier.fillMaxWidth()) {
                            ThemeMode.entries.forEachIndexed { index, option ->
                                SegmentedButton(
                                    shape = SegmentedButtonDefaults.itemShape(
                                        index = index,
                                        count = ThemeMode.entries.size,
                                    ),
                                    onClick = {
                                        settings.update { it.copy(themeMode = option) }
                                    },
                                    selected = current.themeMode == option,
                                    colors = SegmentedButtonDefaults.colors(
                                        activeContainerColor = MaterialTheme.colorScheme.primary,
                                        activeContentColor = MaterialTheme.colorScheme.onPrimary,
                                        activeBorderColor = MaterialTheme.colorScheme.primary,
                                        inactiveContainerColor = MaterialTheme.colorScheme.surfaceVariant,
                                        inactiveContentColor = MaterialTheme.colorScheme.onSurfaceVariant,
                                        inactiveBorderColor = MaterialTheme.colorScheme.outline,
                                    ),
                                    label = { Text(themeModeTitle(option)) },
                                )
                            }
                        }
                        Text(
                            text = stringResource(R.string.settings_theme_caption),
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
            }
        }

        item(key = "display-group") {
            Column {
                SettingsCategoryLabel(stringResource(R.string.settings_group_display))
                SettingsCard {
                    SettingsActionRow(
                        title = stringResource(R.string.language),
                        summary = currentLanguage,
                        onClick = { openLanguageSettings(context) },
                        showChevron = true,
                    )
                    SettingsDivider()
                    SettingsActionRow(
                        title = stringResource(R.string.settings_provider_order),
                        summary = stringResource(R.string.settings_provider_order_summary),
                        onClick = onOpenProviderOrder,
                        showChevron = true,
                    )
                }
            }
        }

        item { Spacer(modifier = Modifier.height(16.dp)) }
    }
}

private enum class SyncDialog { Interval, SmartRefresh }

@Composable
fun SettingsSyncScreen(
    modifier: Modifier = Modifier,
    repository: SummaryRepository,
    settings: SettingsStore,
    tokenStore: TokenStore,
) {
    val context = LocalContext.current
    val resources = LocalResources.current
    val current by settings.state.collectAsState()
    var dialog by remember { mutableStateOf<SyncDialog?>(null) }
    val scope = rememberCoroutineScope()
    val exportManager = remember(context) {
        ExportManager(context.applicationContext, repository)
    }
    val exportJson = rememberLauncherForActivityResult(
        ActivityResultContracts.CreateDocument("application/json"),
    ) { uri ->
        if (uri != null) {
            scope.launch {
                runCatching {
                    exportManager.exportToJSON().readBytes()
                }.onSuccess { bytes ->
                    writeExport(context, uri, bytes, "JSON")
                }.onFailure { error ->
                    toast(
                        context,
                        resources.getString(
                            R.string.settings_export_failed,
                            error.message ?: resources.getString(R.string.unknown_error),
                        ),
                    )
                }
            }
        }
    }
    val exportCsv = rememberLauncherForActivityResult(
        ActivityResultContracts.CreateDocument("text/csv"),
    ) { uri ->
        if (uri != null) {
            scope.launch {
                runCatching {
                    exportManager.exportToCSV().readBytes()
                }.onSuccess { bytes ->
                    writeExport(context, uri, bytes, "CSV")
                }.onFailure { error ->
                    toast(
                        context,
                        resources.getString(
                            R.string.settings_export_failed,
                            error.message ?: resources.getString(R.string.unknown_error),
                        ),
                    )
                }
            }
        }
    }
    val deviceId = remember(context) {
        Settings.Secure.getString(context.contentResolver, Settings.Secure.ANDROID_ID)
            .orEmpty()
            .ifBlank { "android" }
    }

    LazyColumn(
        modifier = modifier.fillMaxSize(),
        contentPadding = PaddingValues(horizontal = 16.dp, vertical = 14.dp),
        verticalArrangement = Arrangement.spacedBy(18.dp),
    ) {
        item(key = "sync-group") {
            Column {
                SettingsCategoryLabel(stringResource(R.string.settings_group_background_sync))
                SettingsCard {
                    SettingsActionRow(
                        title = stringResource(R.string.sync_interval),
                        summary = stringResource(
                            R.string.settings_interval_minutes,
                            current.intervalMinutes,
                        ),
                        onClick = { dialog = SyncDialog.Interval },
                        showChevron = true,
                    )
                    SettingsDivider()
                    SettingsActionRow(
                        title = stringResource(R.string.settings_smart_refresh),
                        summary = smartRefreshTitle(current.smartRefreshMode),
                        onClick = { dialog = SyncDialog.SmartRefresh },
                        showChevron = true,
                    )
                }
            }
        }

        item(key = "local-ollama-group") {
            Column {
                SettingsCategoryLabel(stringResource(R.string.settings_local_ollama))
                SettingsCard {
                    LocalOllamaCardContent(
                        settings = settings,
                        tokenStore = tokenStore,
                        deviceId = deviceId,
                    )
                }
                SettingsFooterNote(stringResource(R.string.settings_local_ollama_info))
            }
        }

        item(key = "export-group") {
            Column {
                SettingsCategoryLabel(stringResource(R.string.settings_group_export))
                SettingsCard {
                    SettingsActionRow(
                        title = stringResource(R.string.settings_export_json),
                        summary = stringResource(R.string.settings_export_json_summary),
                        onClick = { exportJson.launch("llm-stats-export.json") },
                    )
                    SettingsDivider()
                    SettingsActionRow(
                        title = stringResource(R.string.settings_export_csv),
                        summary = stringResource(R.string.settings_export_csv_summary),
                        onClick = { exportCsv.launch("llm-stats-export.csv") },
                    )
                }
                SettingsFooterNote(stringResource(R.string.settings_exports_never))
            }
        }

        item { Spacer(modifier = Modifier.height(16.dp)) }
    }

    when (dialog) {
        null -> Unit
        SyncDialog.Interval -> SingleChoiceDialog(
            title = stringResource(R.string.sync_interval),
            options = SettingsStore.allowedIntervals.map {
                it.toString() to stringResource(R.string.settings_interval_minutes, it)
            },
            selected = current.intervalMinutes.toString(),
            infoText = stringResource(R.string.settings_sync_interval_info),
            onSelect = { value ->
                settings.update { it.copy(intervalMinutes = value.toIntOrNull() ?: 15) }
                SyncScheduler.ensurePeriodic(context)
            },
            onDismiss = { dialog = null },
        )

        SyncDialog.SmartRefresh -> SingleChoiceDialog(
            title = stringResource(R.string.settings_smart_refresh),
            options = SmartRefreshMode.entries.map { it.name to smartRefreshTitle(it) },
            selected = current.smartRefreshMode.name,
            infoText = stringResource(R.string.settings_smart_refresh_info),
            onSelect = { value ->
                val picked = SmartRefreshMode.entries.firstOrNull { it.name == value }
                    ?: SmartRefreshMode.DISABLED
                settings.update { it.copy(smartRefreshMode = picked) }
                SyncScheduler.ensurePeriodic(context)
            },
            onDismiss = { dialog = null },
        )
    }
}

@Composable
fun SettingsServerScreen(
    modifier: Modifier = Modifier,
    repository: SummaryRepository,
    settings: SettingsStore,
    tokenStore: TokenStore,
    onReconfigure: () -> Unit,
) {
    val context = LocalContext.current
    val state by repository.state.collectAsState()
    val current by settings.state.collectAsState()
    val summary = state.summaryOrNull
    var showTagsDialog by remember { mutableStateOf(false) }
    var showSignOutDialog by remember { mutableStateOf(false) }

    LazyColumn(
        modifier = modifier.fillMaxSize(),
        contentPadding = PaddingValues(horizontal = 16.dp, vertical = 14.dp),
        verticalArrangement = Arrangement.spacedBy(18.dp),
    ) {
        item(key = "connection-group") {
            Column {
                SettingsCategoryLabel(stringResource(R.string.connection))
                SettingsCard {
                    SettingsActionRow(
                        title = stringResource(R.string.settings_server),
                        summary = current.serverUrl.ifBlank { stringResource(R.string.settings_not_set) },
                        onClick = onReconfigure,
                        showChevron = true,
                    )
                    SettingsDivider()
                    SettingsActionRow(
                        title = stringResource(R.string.settings_token_status),
                        summary = stringResource(
                            R.string.settings_token_info,
                            versionName(),
                            Format.relative(summary?.generatedAt.orEmpty()),
                        ),
                    )
                }
            }
        }

        item(key = "accounts-api-group") {
            Column {
                SettingsCategoryLabel(stringResource(R.string.settings_group_accounts_api))
                SettingsCard {
                    SettingsActionRow(
                        title = stringResource(R.string.settings_account_tags),
                        summary = stringResource(R.string.settings_account_tags_summary),
                        onClick = { showTagsDialog = true },
                        showChevron = true,
                    )
                    SettingsDivider()
                    SettingsActionRow(
                        title = stringResource(R.string.settings_api_docs),
                        summary = stringResource(R.string.settings_api_docs_summary),
                        onClick = { openUrl(context, apiDocsUrl(current.serverUrl)) },
                        showChevron = true,
                    )
                }
            }
        }

        item(key = "sign-out-group") {
            SettingsCard {
                SettingsActionRow(
                    title = stringResource(R.string.settings_sign_out),
                    summary = stringResource(R.string.settings_sign_out_summary),
                    onClick = { showSignOutDialog = true },
                    isDestructive = true,
                )
            }
        }

        item { Spacer(modifier = Modifier.height(16.dp)) }
    }

    if (showTagsDialog) {
        AccountTagsDialog(
            accounts = summary?.accounts.orEmpty(),
            settings = settings,
            tokenStore = tokenStore,
            context = context,
            onUpdated = {
                repository.requestRefresh()
                SyncScheduler.syncNow(context)
            },
            onDismiss = { showTagsDialog = false },
        )
    }

    if (showSignOutDialog) {
        AlertDialog(
            onDismissRequest = { showSignOutDialog = false },
            title = {
                Text(
                    text = stringResource(R.string.settings_sign_out_confirm_title),
                    color = MaterialTheme.colorScheme.onSurface,
                )
            },
            text = {
                Text(
                    text = stringResource(R.string.settings_sign_out_summary),
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        showSignOutDialog = false
                        repository.signOut()
                    },
                    colors = ButtonDefaults.textButtonColors(
                        contentColor = MaterialTheme.colorScheme.error,
                    ),
                ) {
                    Text(stringResource(R.string.settings_sign_out))
                }
            },
            dismissButton = {
                TextButton(onClick = { showSignOutDialog = false }) {
                    Text(stringResource(R.string.cancel))
                }
            },
        )
    }
}

@Composable
fun SettingsAboutScreen(
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current

    LazyColumn(
        modifier = modifier.fillMaxSize(),
        contentPadding = PaddingValues(horizontal = 16.dp, vertical = 14.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        item(key = "about-card") {
            SettingsCard {
                SettingsActionRow(
                    title = stringResource(R.string.settings_version),
                    summary = stringResource(
                        R.string.settings_version_summary,
                        versionName(),
                        BuildConfig.VERSION_CODE,
                    ),
                )
                SettingsDivider()
                SettingsActionRow(
                    title = stringResource(R.string.settings_source_code),
                    summary = SOURCE_URL.removePrefix("https://"),
                    onClick = { openSource(context) },
                    showChevron = true,
                )
                SettingsDivider()
                SettingsActionRow(
                    title = stringResource(R.string.settings_provider_icons),
                    summary = stringResource(R.string.settings_provider_icons_summary),
                    onClick = { openProviderIcons(context) },
                    showChevron = true,
                )
            }
        }
        item { Spacer(modifier = Modifier.height(16.dp)) }
    }
}

@Composable
private fun BadgePreviewRow(
    badge: String?,
    modeLabel: String,
) {
    Surface(
        modifier = Modifier
            .fillMaxWidth()
            .padding(14.dp),
        shape = RoundedCornerShape(12.dp),
        color = MaterialTheme.colorScheme.surfaceVariant,
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline),
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 14.dp, vertical = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    text = stringResource(R.string.settings_badge_preview),
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Spacer(modifier = Modifier.height(2.dp))
                Text(
                    text = badge ?: "—",
                    style = MaterialTheme.typography.headlineSmall,
                    fontWeight = FontWeight.Bold,
                    color = MaterialTheme.colorScheme.onSurface,
                )
            }
            Box(
                modifier = Modifier
                    .clip(RoundedCornerShape(999.dp))
                    .background(MaterialTheme.colorScheme.primary.copy(alpha = 0.14f))
                    .padding(horizontal = 10.dp, vertical = 5.dp),
            ) {
                Text(
                    text = modeLabel,
                    style = MaterialTheme.typography.labelSmall,
                    fontWeight = FontWeight.Medium,
                    color = MaterialTheme.colorScheme.primary,
                )
            }
        }
    }
}

@Composable
private fun LocalOllamaCardContent(
    settings: SettingsStore,
    tokenStore: TokenStore,
    deviceId: String,
) {
    val resources = LocalResources.current
    var address by remember { mutableStateOf(settings.current.localOllamaUrl) }
    var busy by remember { mutableStateOf(false) }
    var status by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    val sync = remember(settings, tokenStore, deviceId) {
        LocalOllamaSync(settings = settings, tokens = tokenStore, deviceId = deviceId)
    }

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        OutlinedTextField(
            value = address,
            onValueChange = { value ->
                address = value
                settings.update { it.copy(localOllamaUrl = value) }
            },
            label = { Text(stringResource(R.string.settings_local_server_address)) },
            placeholder = { Text("http://192.168.1.50:11434") },
            singleLine = true,
            modifier = Modifier.fillMaxWidth(),
        )
        Button(
            enabled = !busy && address.isNotBlank(),
            onClick = {
                busy = true
                status = resources.getString(R.string.settings_syncing)
                scope.launch {
                    val outcome = sync.sync(address)
                    status = when (outcome) {
                        is LocalOllamaSync.Outcome.Success ->
                            resources.getString(R.string.settings_synced_models, outcome.models.size)
                        is LocalOllamaSync.Outcome.LocalFailure ->
                            resources.getString(R.string.settings_local_failure, outcome.reason)
                        is LocalOllamaSync.Outcome.ServerFailure ->
                            resources.getString(R.string.settings_server_failure, outcome.reason)
                    }
                    busy = false
                }
            },
        ) {
            Text(
                if (busy) {
                    stringResource(R.string.settings_syncing)
                } else {
                    stringResource(R.string.settings_sync_now)
                },
            )
        }
        status?.let {
            Text(
                text = it,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

@Composable
private fun AccountTagsDialog(
    accounts: List<AccountSummary>,
    settings: SettingsStore,
    tokenStore: TokenStore,
    context: Context,
    onUpdated: () -> Unit,
    onDismiss: () -> Unit,
) {
    val scope = rememberCoroutineScope()
    var overrides by remember { mutableStateOf<Map<String, String>>(emptyMap()) }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = {
            Text(
                stringResource(R.string.settings_account_tags),
                color = MaterialTheme.colorScheme.onSurface,
            )
        },
        text = {
            Column(modifier = Modifier.verticalScroll(rememberScrollState())) {
                if (accounts.isEmpty()) {
                    Text(
                        text = stringResource(R.string.settings_account_tags_empty),
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                for (account in accounts) {
                    val tag = overrides[account.id] ?: account.tag
                    Column(modifier = Modifier.padding(vertical = 6.dp)) {
                        Text(
                            text = account.label,
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.onSurface,
                        )
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            for (option in listOf(
                                stringResource(R.string.personal),
                                stringResource(R.string.work),
                            )) {
                                FilterChip(
                                    selected = tag.equals(option, ignoreCase = true),
                                    onClick = {
                                        overrides = overrides + (account.id to option)
                                        scope.launch {
                                            val ok = withContext(Dispatchers.IO) {
                                                ApiClient(
                                                    settings.current.serverUrl,
                                                    tokenStore.load().orEmpty(),
                                                ).updateAccountTag(account.id, option)
                                            }
                                            if (ok) {
                                                toast(context, "${account.label}: $option")
                                                onUpdated()
                                            } else {
                                                toast(
                                                    context,
                                                    context.getString(R.string.settings_tag_update_failed),
                                                )
                                            }
                                        }
                                    },
                                    label = { Text(option) },
                                )
                            }
                        }
                    }
                }
            }
        },
        confirmButton = {
            TextButton(onClick = onDismiss) { Text(stringResource(R.string.done)) }
        },
    )
}

/**
 * Tracks notification permission and battery-optimisation exemption, refreshing
 * whenever the Activity resumes so banners clear immediately after returning
 * from Android system settings.
 */
@Composable
private fun rememberSystemChecks(context: Context): Pair<Boolean, Boolean> {
    var notificationsEnabled by remember(context) {
        mutableStateOf(NotificationManagerCompat.from(context).areNotificationsEnabled())
    }
    var batteryExempt by remember(context) {
        mutableStateOf(isIgnoringBatteryOptimizations(context))
    }
    val lifecycleOwner = LocalLifecycleOwner.current
    DisposableEffect(lifecycleOwner, context) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_RESUME) {
                notificationsEnabled = NotificationManagerCompat.from(context).areNotificationsEnabled()
                batteryExempt = isIgnoringBatteryOptimizations(context)
            }
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        onDispose { lifecycleOwner.lifecycle.removeObserver(observer) }
    }
    return notificationsEnabled to batteryExempt
}

private fun apiDocsUrl(serverUrl: String): String {
    val base = serverUrl.trim().trimEnd('/')
    if (base.isEmpty()) return SOURCE_URL
    val withScheme = if (base.startsWith("http://", true) || base.startsWith("https://", true)) {
        base
    } else {
        "https://$base"
    }
    return "$withScheme/docs"
}

@Composable
private fun themeModeTitle(mode: ThemeMode): String = when (mode) {
    ThemeMode.SYSTEM -> stringResource(R.string.theme_system)
    ThemeMode.LIGHT -> stringResource(R.string.theme_light)
    ThemeMode.DARK -> stringResource(R.string.theme_dark)
}

@Composable
private fun badgeModeTitle(mode: BadgeMode): String = when (mode) {
    BadgeMode.TOTAL -> stringResource(R.string.badge_mode_total)
    BadgeMode.PREFERRED_PROVIDER -> stringResource(R.string.badge_mode_preferred_provider)
    BadgeMode.LOWEST_PERCENT -> stringResource(R.string.badge_mode_lowest_percent)
    BadgeMode.ACCOUNT -> stringResource(R.string.badge_mode_account)
}

@Composable
private fun smartRefreshTitle(mode: SmartRefreshMode): String = when (mode) {
    SmartRefreshMode.DISABLED -> stringResource(R.string.smart_refresh_off)
    SmartRefreshMode.BATTERY_FRIENDLY -> stringResource(R.string.smart_refresh_battery)
    SmartRefreshMode.ADAPTIVE -> stringResource(R.string.smart_refresh_adaptive)
}

private fun previewBadge(
    mode: BadgeMode,
    current: SettingsStore.Settings,
    summary: com.llmstats.android.domain.Summary?,
): String? {
    summary ?: return null
    return Badge.value(
        mode = mode,
        summary = summary,
        preferredProvider = current.preferredProvider,
        preferredAccountId = current.preferredAccountId,
    )
}

/** Applies a badge-affecting change without waiting for the next sync. */
private fun repaint(context: Context, repository: SummaryRepository) {
    QuotaNotifier.render(context, repository.current)
}

/**
 * Version from the generated `BuildConfig`, which is filled from
 * `android/gradle.properties`. A build with the property blank still shows a
 * readable label instead of an empty `()`.
 */
private fun versionName(): String =
    BuildConfig.VERSION_NAME.takeIf { it.isNotBlank() } ?: "unknown"

/** Kept as a constant so the displayed text and the intent cannot drift apart. */
private const val SOURCE_URL = "https://github.com/markocoric/llm-stats"

private const val PROVIDER_ICONS_URL = "https://devicons.io"

private fun openSource(context: Context) {
    openUrl(context, SOURCE_URL)
}

private fun openProviderIcons(context: Context) {
    openUrl(context, PROVIDER_ICONS_URL)
}

private fun writeExport(context: Context, uri: Uri, bytes: ByteArray, label: String) {
    runCatching {
        context.contentResolver.openOutputStream(uri)?.use { it.write(bytes) }
            ?: error("Could not open destination")
    }.onSuccess {
        toast(context, context.getString(R.string.settings_export_saved, label))
    }.onFailure { error ->
        toast(
            context,
            context.getString(
                R.string.settings_export_failed,
                error.message ?: context.getString(R.string.unknown_error),
            ),
        )
    }
}

private fun toast(context: Context, message: String) {
    Toast.makeText(context, message, Toast.LENGTH_SHORT).show()
}

private fun openUrl(context: Context, url: String) {
    // No browser installed is a legitimate device state; a preference row must
    // never crash the screen.
    runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url))) }
}

private fun openLanguageSettings(context: Context) {
    val intent = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
        Intent(
            Settings.ACTION_APP_LOCALE_SETTINGS,
            Uri.fromParts("package", context.packageName, null),
        )
    } else {
        Intent(Settings.ACTION_LOCALE_SETTINGS)
    }
    runCatching { context.startActivity(intent) }
}

private fun openNotificationSettings(context: Context) {
    val intent = Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS)
        .putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName)
    runCatching { context.startActivity(intent) }
}

private fun isIgnoringBatteryOptimizations(context: Context): Boolean {
    val manager = context.getSystemService(Context.POWER_SERVICE) as?
        android.os.PowerManager ?: return true
    return manager.isIgnoringBatteryOptimizations(context.packageName)
}

@Suppress("BatteryLife") // Explicit, explained user action — no silent request.
private fun openBatterySettings(context: Context) {
    runCatching {
        context.startActivity(Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS))
    }
}
