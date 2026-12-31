package com.llmstats.android.ui.settings

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.Settings
import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.clickable
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Build
import androidx.compose.material.icons.filled.Edit
import androidx.compose.material.icons.filled.Info
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material.icons.filled.Menu
import androidx.compose.material.icons.filled.Notifications
import androidx.compose.material.icons.filled.Person
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.filled.Star
import androidx.compose.material.icons.filled.Warning
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.core.app.NotificationManagerCompat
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

private enum class PrefDialog {
    BadgeMode,
    Provider,
    Account,
    Interval,
    SmartRefresh,
    AccountTags,
}

/**
 * Material 3 preference screen.
 *
 * Uses the platform pattern instead of a custom scrolling Column: one Scaffold
 * owns the insets (see AppRoot), a TopAppBar owns the back arrow, and content is a
 * LazyColumn of sections containing ListItems, switches and single-choice
 * dialogs. Every section is expanded so all options are visible without taps.
 * All text colours are explicit so the fixed dashboard palette cannot leave
 * dark-on-dark or white-on-white labels.
 *
 * Settings are observed through `SettingsStore.state`, so a change recomposes the
 * row that shows the current value instead of relying on an incidental redraw.
 */
@Composable
fun SettingsScreen(
    modifier: Modifier = Modifier,
    repository: SummaryRepository,
    settings: SettingsStore,
    tokenStore: TokenStore,
    onReconfigure: () -> Unit,
    onOpenAlerts: () -> Unit,
    onOpenBudgets: () -> Unit,
    onOpenProviderOrder: () -> Unit,
) {
    val context = LocalContext.current
    val resources = LocalResources.current
    val state by repository.state.collectAsState()
    val current by settings.state.collectAsState()
    val summary = state.summaryOrNull
    var dialog by remember { mutableStateOf<PrefDialog?>(null) }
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
                    toast(context, resources.getString(R.string.settings_export_failed, error.message ?: resources.getString(R.string.unknown_error)))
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
                    toast(context, resources.getString(R.string.settings_export_failed, error.message ?: resources.getString(R.string.unknown_error)))
                }
            }
        }
    }

    val deviceId = remember(context) {
        Settings.Secure.getString(context.contentResolver, Settings.Secure.ANDROID_ID)
            .orEmpty()
            .ifBlank { "android" }
    }
    val mode = BadgeMode.fromStorageKey(current.badgeMode)
    val notificationsEnabled = NotificationManagerCompat.from(context).areNotificationsEnabled()
    val batteryExempt = isIgnoringBatteryOptimizations(context)

    LazyColumn(
        modifier = modifier.fillMaxSize(),
        contentPadding = PaddingValues(vertical = 8.dp),
    ) {
        item(key = "badge") {
            SettingsSection(title = stringResource(R.string.settings_section_badge), icon = Icons.Filled.Star) {
                PreferenceRow(
                    icon = Icons.Filled.Info,
                    title = stringResource(R.string.settings_what_to_show),
                    summary = badgeModeTitle(mode),
                    onClick = { dialog = PrefDialog.BadgeMode },
                )
                if (mode == BadgeMode.PREFERRED_PROVIDER) {
                    val provider = current.preferredProvider
                    PreferenceRow(
                        icon = Icons.Filled.Person,
                        title = stringResource(R.string.settings_preferred_provider),
                        summary = if (provider.isBlank()) stringResource(R.string.none) else ProviderCatalog.title(provider),
                        onClick = { dialog = PrefDialog.Provider },
                    )
                }
                if (mode == BadgeMode.ACCOUNT) {
                    val accountId = current.preferredAccountId
                    val label = summary?.accounts?.firstOrNull { it.id == accountId }?.label
                    PreferenceRow(
                        icon = Icons.Filled.Person,
                        title = stringResource(R.string.settings_preferred_account),
                        summary = label ?: stringResource(R.string.none),
                        onClick = { dialog = PrefDialog.Account },
                    )
                }
                BadgePreviewCard(badge = previewBadge(mode, current, summary))
            }
        }

        item(key = "appearance") {
            SettingsSection(title = stringResource(R.string.appearance), icon = Icons.Filled.Edit) {
                PreferenceRow(
                    icon = Icons.Filled.Menu,
                    title = stringResource(R.string.settings_provider_order),
                    summary = stringResource(R.string.settings_provider_order_summary),
                    onClick = onOpenProviderOrder,
                )
                for (option in ThemeMode.entries) {
                    ThemeChoiceRow(
                        mode = option,
                        selected = current.themeMode,
                        onSelect = { picked ->
                            settings.update { it.copy(themeMode = picked) }
                        },
                    )
                }
            }
        }

        item(key = "language") {
            SettingsSection(title = stringResource(R.string.language), icon = Icons.Filled.Edit) {
                val configuration = LocalConfiguration.current
                val currentLanguage = when (configuration.locales[0].language) {
                    "sr" -> stringResource(R.string.language_serbian)
                    else -> stringResource(R.string.language_english)
                }
                PreferenceRow(
                    icon = Icons.Filled.Edit,
                    title = stringResource(R.string.language),
                    summary = currentLanguage,
                    onClick = { openLanguageSettings(context) },
                )
            }
        }

        item(key = "sync-data") {
            SettingsSection(title = stringResource(R.string.settings_sync_data), icon = Icons.Filled.Refresh) {
                PreferenceRow(
                    icon = Icons.Filled.Refresh,
                    title = stringResource(R.string.sync_interval),
                    summary = stringResource(R.string.settings_interval_minutes, current.intervalMinutes),
                    onClick = { dialog = PrefDialog.Interval },
                )
                InfoText(stringResource(R.string.settings_sync_interval_info))
                PreferenceRow(
                    icon = Icons.Filled.Info,
                    title = stringResource(R.string.settings_export_json),
                    summary = stringResource(R.string.settings_export_json_summary),
                    onClick = { exportJson.launch("llm-stats-export.json") },
                )
                PreferenceRow(
                    icon = Icons.Filled.Info,
                    title = stringResource(R.string.settings_export_csv),
                    summary = stringResource(R.string.settings_export_csv_summary),
                    onClick = { exportCsv.launch("llm-stats-export.csv") },
                )
                InfoText(stringResource(R.string.settings_exports_never))
            }
        }

        item(key = "smart-refresh") {
            SettingsSection(title = stringResource(R.string.settings_smart_refresh), icon = Icons.Filled.Refresh) {
                val smartMode = current.smartRefreshMode
                PreferenceRow(
                    icon = Icons.Filled.Refresh,
                    title = stringResource(R.string.settings_smart_refresh),
                    summary = smartRefreshTitle(smartMode),
                    onClick = { dialog = PrefDialog.SmartRefresh },
                )
                InfoText(stringResource(R.string.settings_smart_refresh_info))
            }
        }

        item(key = "local-ollama") {
            SettingsSection(title = stringResource(R.string.settings_local_ollama), icon = Icons.Filled.Build) {
                LocalOllamaSettings(
                    settings = settings,
                    tokenStore = tokenStore,
                    deviceId = deviceId,
                )
            }
        }

        item(key = "notifications") {
            SettingsSection(title = stringResource(R.string.notifications), icon = Icons.Filled.Notifications) {
                SwitchRow(
                    icon = Icons.Filled.Notifications,
                    title = stringResource(R.string.settings_warning_alerts),
                    subtitle = stringResource(R.string.settings_warning_alerts_subtitle),
                    checked = current.alertsEnabled,
                    onChange = { enabled -> settings.update { it.copy(alertsEnabled = enabled) } },
                )
                val active = current.alertRules.count { it.enabled }
                PreferenceRow(
                    icon = Icons.Filled.Notifications,
                    title = stringResource(R.string.smart_alerts),
                    summary = if (active == 0) stringResource(R.string.settings_no_rules) else stringResource(R.string.settings_active_rules, active),
                    onClick = onOpenAlerts,
                )
                val activeBudgets = current.budgets.size
                PreferenceRow(
                    icon = Icons.Filled.Info,
                    title = stringResource(R.string.settings_monthly_budgets),
                    summary = if (activeBudgets == 0) {
                        stringResource(R.string.settings_no_budgets)
                    } else {
                        stringResource(R.string.settings_budgets_configured, activeBudgets)
                    },
                    onClick = onOpenBudgets,
                )
                SwitchRow(
                    icon = Icons.Filled.Lock,
                    title = stringResource(R.string.settings_keep_badge),
                    subtitle = stringResource(R.string.settings_keep_badge_subtitle),
                    checked = current.repinAfterDismissal,
                    onChange = { enabled ->
                        settings.update { it.copy(repinAfterDismissal = enabled) }
                    },
                )
                if (!notificationsEnabled) {
                    StatusRow(
                        icon = Icons.Filled.Warning,
                        text = stringResource(R.string.settings_notifications_disabled),
                        isError = true,
                    )
                    PreferenceRow(
                        icon = Icons.Filled.Settings,
                        title = stringResource(R.string.settings_open_notification_settings),
                        onClick = { openNotificationSettings(context) },
                    )
                }
                if (!batteryExempt) {
                    InfoText(stringResource(R.string.settings_battery_optimisation_info))
                    PreferenceRow(
                        icon = Icons.Filled.Warning,
                        title = stringResource(R.string.settings_battery_settings),
                        onClick = { openBatterySettings(context) },
                    )
                }
            }
        }

        item(key = "connection") {
            SettingsSection(title = stringResource(R.string.connection), icon = Icons.Filled.Settings) {
                PreferenceRow(
                    icon = Icons.Filled.Info,
                    title = stringResource(R.string.settings_server),
                    summary = current.serverUrl.ifBlank { stringResource(R.string.settings_not_set) },
                    onClick = onReconfigure,
                )
                InfoText(
                    stringResource(
                        R.string.settings_token_info,
                        BuildConfig.VERSION_NAME,
                        Format.relative(summary?.generatedAt.orEmpty()),
                    ),
                )
                PreferenceRow(
                    icon = Icons.Filled.Edit,
                    title = stringResource(R.string.settings_account_tags),
                    summary = stringResource(R.string.settings_account_tags_summary),
                    onClick = { dialog = PrefDialog.AccountTags },
                )
                PreferenceRow(
                    icon = Icons.Filled.Info,
                    title = stringResource(R.string.settings_api_docs),
                    summary = stringResource(R.string.settings_api_docs_summary),
                    onClick = { openUrl(context, apiDocsUrl(current.serverUrl)) },
                )
                HorizontalDivider(modifier = Modifier.padding(vertical = 8.dp))
                PreferenceRow(
                    icon = Icons.Filled.Warning,
                    title = stringResource(R.string.settings_change_server),
                    onClick = onReconfigure,
                )
                PreferenceRow(
                    icon = Icons.Filled.Lock,
                    title = stringResource(R.string.settings_sign_out),
                    summary = stringResource(R.string.settings_sign_out_summary),
                    onClick = { repository.signOut() },
                    isDestructive = true,
                )
            }
        }

        item(key = "about") {
            SettingsSection(title = stringResource(R.string.about), icon = Icons.Filled.Info) {
                PreferenceRow(
                    icon = Icons.Filled.Info,
                    title = stringResource(R.string.settings_version),
                    summary = stringResource(R.string.settings_version_summary, versionName(), BuildConfig.VERSION_CODE),
                )
                PreferenceRow(
                    icon = Icons.Filled.Build,
                    title = stringResource(R.string.settings_source_code),
                    summary = SOURCE_URL.removePrefix("https://"),
                    onClick = { openSource(context) },
                )
                PreferenceRow(
                    icon = Icons.Filled.Info,
                    title = stringResource(R.string.settings_provider_icons),
                    summary = stringResource(R.string.settings_provider_icons_summary),
                    onClick = { openProviderIcons(context) },
                )
            }
        }
        item { Spacer(modifier = Modifier.height(32.dp)) }
    }

    when (val open = dialog) {
        null -> Unit
        PrefDialog.BadgeMode -> SingleChoiceDialog(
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

        PrefDialog.Provider -> SingleChoiceDialog(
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

        PrefDialog.Account -> SingleChoiceDialog(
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

        PrefDialog.AccountTags -> AccountTagsDialog(
            accounts = summary?.accounts.orEmpty(),
            settings = settings,
            tokenStore = tokenStore,
            context = context,
            onUpdated = {
                repository.requestRefresh()
                SyncScheduler.syncNow(context)
            },
            onDismiss = { dialog = null },
        )

        PrefDialog.Interval -> SingleChoiceDialog(
            title = stringResource(R.string.sync_interval),
            options = SettingsStore.allowedIntervals.map { it.toString() to stringResource(R.string.settings_interval_minutes, it) },
            selected = current.intervalMinutes.toString(),
            onSelect = { value ->
                settings.update { it.copy(intervalMinutes = value.toIntOrNull() ?: 15) }
                SyncScheduler.ensurePeriodic(context)
            },
            onDismiss = { dialog = null },
        )

        PrefDialog.SmartRefresh -> SingleChoiceDialog(
            title = stringResource(R.string.settings_smart_refresh),
            options = SmartRefreshMode.entries.map { it.name to smartRefreshTitle(it) },
            selected = current.smartRefreshMode.name,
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

/** Visual heading that groups the settings below it without collapsing them. */
@Composable
private fun SectionHeader(title: String, icon: ImageVector) {
    ListItem(
        modifier = Modifier.fillMaxWidth(),
        leadingContent = {
            Icon(
                imageVector = icon,
                contentDescription = null,
                tint = MaterialTheme.colorScheme.primary,
            )
        },
        headlineContent = {
            Text(
                text = title,
                style = MaterialTheme.typography.titleMedium,
                color = MaterialTheme.colorScheme.onSurface,
            )
        },
    )
}

/** A settings group whose rows are always visible below its header. */
@Composable
private fun SettingsSection(
    title: String,
    icon: ImageVector,
    content: @Composable () -> Unit,
) {
    Column(modifier = Modifier.fillMaxWidth()) {
        SectionHeader(title = title, icon = icon)
        content()
    }
}

/**
 * Standard single-line preference with an optional current-value summary.
 *
 * A `null` [onClick] renders a plain, non-clickable row (the About/version entry),
 * so the row does not advertise an action that has none.
 */
@Composable
private fun PreferenceRow(
    icon: ImageVector,
    title: String,
    summary: String? = null,
    onClick: (() -> Unit)? = null,
    isDestructive: Boolean = false,
) {
    val contentColor = if (isDestructive) {
        MaterialTheme.colorScheme.error
    } else {
        MaterialTheme.colorScheme.onSurface
    }
    ListItem(
        modifier = Modifier
            .fillMaxWidth()
            .then(if (onClick != null) Modifier.clickable(onClick = onClick) else Modifier),
        leadingContent = {
            Icon(icon, contentDescription = null, tint = contentColor)
        },
        headlineContent = {
            Text(title, color = contentColor)
        },
        supportingContent = summary?.let {
            { Text(it, color = MaterialTheme.colorScheme.onSurfaceVariant) }
        },
    )
}

/** Standard switch preference: both the row and the switch toggle it. */
@Composable
private fun SwitchRow(
    icon: ImageVector,
    title: String,
    subtitle: String,
    checked: Boolean,
    onChange: (Boolean) -> Unit,
) {
    ListItem(
        modifier = Modifier
            .fillMaxWidth()
            .clickable { onChange(!checked) },
        leadingContent = { Icon(icon, contentDescription = null) },
        headlineContent = { Text(title, color = MaterialTheme.colorScheme.onSurface) },
        supportingContent = {
            Text(subtitle, color = MaterialTheme.colorScheme.onSurfaceVariant)
        },
        trailingContent = {
            Switch(checked = checked, onCheckedChange = onChange)
        },
    )
}

@Composable
private fun StatusRow(icon: ImageVector, text: String, isError: Boolean) {
    val color = if (isError) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant
    Row(
        modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(icon, contentDescription = null, tint = color)
        Spacer(modifier = Modifier.width(10.dp))
        Text(text, style = MaterialTheme.typography.bodySmall, color = color)
    }
}

@Composable
private fun InfoText(text: String) {
    Text(
        text = text,
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.padding(horizontal = 16.dp, vertical = 6.dp),
    )
}

@Composable
private fun BadgePreviewCard(badge: String?) {
    Card(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp, vertical = 8.dp),
        shape = RoundedCornerShape(12.dp),
        colors = CardDefaults.cardColors(
            containerColor = MaterialTheme.colorScheme.surfaceVariant,
        ),
    ) {
        Column(modifier = Modifier.padding(16.dp)) {
            Text(
                text = stringResource(R.string.settings_badge_preview),
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Text(
                text = badge ?: "—",
                style = MaterialTheme.typography.headlineSmall,
                color = MaterialTheme.colorScheme.onSurface,
            )
        }
    }
}

/** Material 3 single-choice preference dialog (the platform's ListPreference). */
@Composable
private fun SingleChoiceDialog(
    title: String,
    options: List<Pair<String, String>>,
    selected: String,
    onSelect: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title, color = MaterialTheme.colorScheme.onSurface) },
        text = {
            Column {
                for ((value, label) in options) {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clickable {
                                onSelect(value)
                                onDismiss()
                            }
                            .padding(vertical = 4.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        RadioButton(
                            selected = value == selected,
                            onClick = {
                                onSelect(value)
                                onDismiss()
                            },
                        )
                        Spacer(modifier = Modifier.width(8.dp))
                        Text(label, color = MaterialTheme.colorScheme.onSurface)
                    }
                }
            }
        },
        confirmButton = {
            TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) }
        },
    )
}


@Composable
private fun LocalOllamaSettings(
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
        modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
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
        ) { Text(if (busy) stringResource(R.string.settings_syncing) else stringResource(R.string.settings_sync_now)) }
        status?.let {
            Text(
                text = it,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        InfoText(stringResource(R.string.settings_local_ollama_info))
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
        title = { Text(stringResource(R.string.settings_account_tags), color = MaterialTheme.colorScheme.onSurface) },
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
                            for (option in listOf(stringResource(R.string.personal), stringResource(R.string.work))) {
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
                                                toast(context, context.getString(R.string.settings_tag_update_failed))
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
private fun ThemeChoiceRow(
    mode: ThemeMode,
    selected: ThemeMode,
    onSelect: (ThemeMode) -> Unit,
) {
    ListItem(
        modifier = Modifier
            .fillMaxWidth()
            .clickable { onSelect(mode) },
        headlineContent = {
            Text(
                text = themeModeTitle(mode),
                color = MaterialTheme.colorScheme.onSurface,
            )
        },
        trailingContent = {
            RadioButton(
                selected = mode == selected,
                onClick = { onSelect(mode) },
            )
        },
    )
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
        toast(context, context.getString(R.string.settings_export_failed, error.message ?: context.getString(R.string.unknown_error)))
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
