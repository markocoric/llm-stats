package com.llmstats.android.ui.settings

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.Settings
import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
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
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.KeyboardArrowUp
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material.icons.filled.Notifications
import androidx.compose.material.icons.filled.Person
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.filled.Star
import androidx.compose.material.icons.filled.Warning
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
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
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.core.app.NotificationManagerCompat
import com.llmstats.android.BuildConfig
import com.llmstats.android.data.ExportManager
import com.llmstats.android.data.SettingsStore
import com.llmstats.android.data.SummaryRepository
import com.llmstats.android.data.summaryOrNull
import com.llmstats.android.domain.Badge
import com.llmstats.android.domain.BadgeMode
import com.llmstats.android.domain.Format
import com.llmstats.android.domain.ProviderCatalog
import com.llmstats.android.domain.ThemeMode
import com.llmstats.android.notify.QuotaNotifier
import com.llmstats.android.sync.SyncScheduler
import kotlinx.coroutines.launch

private enum class PrefDialog { BadgeMode, Provider, Account, Interval }

/**
 * Material 3 preference screen.
 *
 * Uses the platform pattern instead of a custom scrolling Column: one Scaffold
 * owns the insets (see AppRoot), a TopAppBar owns the back arrow, and content is a
 * LazyColumn of collapsible sections containing ListItems, switches and
 * single-choice dialogs. Sections start collapsed so every group stays visible
 * without scrolling. All text colours are explicit so the fixed dashboard palette
 * cannot leave dark-on-dark or white-on-white labels.
 *
 * Settings are observed through `SettingsStore.state`, so a change recomposes the
 * row that shows the current value instead of relying on an incidental redraw.
 */
@Composable
fun SettingsScreen(
    modifier: Modifier = Modifier,
    repository: SummaryRepository,
    settings: SettingsStore,
    onReconfigure: () -> Unit,
    onOpenAlerts: () -> Unit,
    onOpenBudgets: () -> Unit,
) {
    val context = LocalContext.current
    val state by repository.state.collectAsState()
    val current by settings.state.collectAsState()
    val summary = state.summaryOrNull
    var dialog by remember { mutableStateOf<PrefDialog?>(null) }
    val scope = rememberCoroutineScope()
    val exportManager = remember(context) {
        ExportManager(context.applicationContext, settings, repository)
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
                    toast(context, "Export failed: ${error.message ?: "unknown error"}")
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
                    toast(context, "Export failed: ${error.message ?: "unknown error"}")
                }
            }
        }
    }

    val mode = BadgeMode.fromStorageKey(current.badgeMode)
    val notificationsEnabled = NotificationManagerCompat.from(context).areNotificationsEnabled()
    val batteryExempt = isIgnoringBatteryOptimizations(context)

    LazyColumn(
        modifier = modifier.fillMaxSize(),
        contentPadding = PaddingValues(vertical = 8.dp),
    ) {
        item(key = "badge") {
            CollapsibleSection(title = "Badge", icon = Icons.Filled.Star) {
                PreferenceRow(
                    icon = Icons.Filled.Info,
                    title = "What to show",
                    summary = mode.title,
                    onClick = { dialog = PrefDialog.BadgeMode },
                )
                if (mode == BadgeMode.PREFERRED_PROVIDER) {
                    val provider = current.preferredProvider
                    PreferenceRow(
                        icon = Icons.Filled.Person,
                        title = "Preferred provider",
                        summary = if (provider.isBlank()) "None" else ProviderCatalog.title(provider),
                        onClick = { dialog = PrefDialog.Provider },
                    )
                }
                if (mode == BadgeMode.ACCOUNT) {
                    val accountId = current.preferredAccountId
                    val label = summary?.accounts?.firstOrNull { it.id == accountId }?.label
                    PreferenceRow(
                        icon = Icons.Filled.Person,
                        title = "Preferred account",
                        summary = label ?: "None",
                        onClick = { dialog = PrefDialog.Account },
                    )
                }
                BadgePreviewCard(badge = previewBadge(mode, current, summary))
            }
        }

        item(key = "appearance") {
            CollapsibleSection(title = "Appearance", icon = Icons.Filled.Edit) {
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

        item(key = "sync-data") {
            CollapsibleSection(title = "Sync & Data", icon = Icons.Filled.Refresh) {
                PreferenceRow(
                    icon = Icons.Filled.Refresh,
                    title = "Sync interval",
                    summary = "${current.intervalMinutes} min",
                    onClick = { dialog = PrefDialog.Interval },
                )
                InfoText(
                    "The server re-polls providers every 5 minutes; the badge is at worst " +
                        "that plus this interval old. Android defers background work to " +
                        "save battery, so exact freshness is not promised.",
                )
                PreferenceRow(
                    icon = Icons.Filled.Info,
                    title = "Export to JSON",
                    summary = "Accounts, latest snapshots, alert rules and budgets (no token)",
                    onClick = { exportJson.launch("llm-stats-export.json") },
                )
                PreferenceRow(
                    icon = Icons.Filled.Info,
                    title = "Export to CSV",
                    summary = "Spreadsheet-friendly export of the same data (no token)",
                    onClick = { exportCsv.launch("llm-stats-export.csv") },
                )
                InfoText(
                    "Exports never include the access token, which stays in the Android Keystore.",
                )
            }
        }

        item(key = "notifications") {
            CollapsibleSection(title = "Notifications", icon = Icons.Filled.Notifications) {
                SwitchRow(
                    icon = Icons.Filled.Notifications,
                    title = "Warning alerts",
                    subtitle = "One notice per account per day when it drops below its threshold.",
                    checked = current.alertsEnabled,
                    onChange = { enabled -> settings.update { it.copy(alertsEnabled = enabled) } },
                )
                val active = current.alertRules.count { it.enabled }
                PreferenceRow(
                    icon = Icons.Filled.Notifications,
                    title = "Smart alerts",
                    summary = if (active == 0) "No rules configured" else "$active active rules",
                    onClick = onOpenAlerts,
                )
                val activeBudgets = current.budgets.size
                PreferenceRow(
                    icon = Icons.Filled.Info,
                    title = "Monthly budgets",
                    summary = if (activeBudgets == 0) {
                        "No budgets configured"
                    } else {
                        "$activeBudgets configured"
                    },
                    onClick = onOpenBudgets,
                )
                SwitchRow(
                    icon = Icons.Filled.Lock,
                    title = "Keep the badge (pin)",
                    subtitle = "Android lets you swipe away even a permanent notification, so " +
                        "this puts it straight back. After three quick swipes it stops until " +
                        "the next sync, so insisting still works.",
                    checked = current.repinAfterDismissal,
                    onChange = { enabled ->
                        settings.update { it.copy(repinAfterDismissal = enabled) }
                    },
                )
                if (!notificationsEnabled) {
                    StatusRow(
                        icon = Icons.Filled.Warning,
                        text = "Notifications are disabled for this app, so the badge cannot appear.",
                        isError = true,
                    )
                    PreferenceRow(
                        icon = Icons.Filled.Settings,
                        title = "Open notification settings",
                        onClick = { openNotificationSettings(context) },
                    )
                }
                if (!batteryExempt) {
                    InfoText(
                        "Battery optimisation can delay or stop sync on aggressive devices " +
                            "(Xiaomi, Huawei, Samsung). If the badge goes stale, allow " +
                            "LLM Stats to run in the background.",
                    )
                    PreferenceRow(
                        icon = Icons.Filled.Warning,
                        title = "Battery optimisation settings",
                        onClick = { openBatterySettings(context) },
                    )
                }
            }
        }

        item(key = "connection") {
            CollapsibleSection(title = "Connection", icon = Icons.Filled.Settings) {
                PreferenceRow(
                    icon = Icons.Filled.Info,
                    title = "Server",
                    summary = current.serverUrl.ifBlank { "not set" },
                    onClick = onReconfigure,
                )
                InfoText(
                    "Token is stored in the Android Keystore · app ${BuildConfig.VERSION_NAME} · " +
                        "last sync ${Format.relative(summary?.generatedAt.orEmpty())}",
                )
                HorizontalDivider(modifier = Modifier.padding(vertical = 8.dp))
                PreferenceRow(
                    icon = Icons.Filled.Warning,
                    title = "Change server",
                    onClick = onReconfigure,
                )
                PreferenceRow(
                    icon = Icons.Filled.Lock,
                    title = "Sign out",
                    summary = "Clears the token and cached data on this device",
                    onClick = { repository.signOut() },
                    isDestructive = true,
                )
            }
        }

        item(key = "about") {
            CollapsibleSection(title = "About", icon = Icons.Filled.Info) {
                PreferenceRow(
                    icon = Icons.Filled.Info,
                    title = "Version",
                    summary = "LLM Stats ${versionName()} (${BuildConfig.VERSION_CODE})",
                )
                PreferenceRow(
                    icon = Icons.Filled.Build,
                    title = "Source code",
                    summary = SOURCE_URL.removePrefix("https://"),
                    onClick = { openSource(context) },
                )
                PreferenceRow(
                    icon = Icons.Filled.Info,
                    title = "Provider icons",
                    summary = "From devicons.io (MIT License)",
                    onClick = { openProviderIcons(context) },
                )
            }
        }
        item { Spacer(modifier = Modifier.height(32.dp)) }
    }

    when (val open = dialog) {
        null -> Unit
        PrefDialog.BadgeMode -> SingleChoiceDialog(
            title = "What to show",
            options = BadgeMode.entries.map { it.storageKey to it.title },
            selected = mode.storageKey,
            onSelect = { key ->
                settings.update { it.copy(badgeMode = key) }
                repository.invalidateServerBadge()
                repaint(context, repository)
                SyncScheduler.syncNow(context)
            },
            onDismiss = { dialog = null },
        )

        PrefDialog.Provider -> SingleChoiceDialog(
            title = "Preferred provider",
            options = buildList {
                add("" to "None")
                summary?.accounts
                    ?.map { it.provider }
                    ?.distinct()
                    ?.sorted()
                    ?.forEach { add(it to ProviderCatalog.title(it)) }
            },
            selected = current.preferredProvider,
            onSelect = { value ->
                settings.update { it.copy(preferredProvider = value) }
                repository.invalidateServerBadge()
                repaint(context, repository)
                SyncScheduler.syncNow(context)
            },
            onDismiss = { dialog = null },
        )

        PrefDialog.Account -> SingleChoiceDialog(
            title = "Preferred account",
            options = buildList {
                add("" to "None")
                summary?.accounts?.forEach { add(it.id to it.label) }
            },
            selected = current.preferredAccountId,
            onSelect = { value ->
                settings.update { it.copy(preferredAccountId = value) }
                repository.invalidateServerBadge()
                repaint(context, repository)
                SyncScheduler.syncNow(context)
            },
            onDismiss = { dialog = null },
        )

        PrefDialog.Interval -> SingleChoiceDialog(
            title = "Sync interval",
            options = SettingsStore.allowedIntervals.map { it.toString() to "$it min" },
            selected = current.intervalMinutes.toString(),
            onSelect = { value ->
                settings.update { it.copy(intervalMinutes = value.toIntOrNull() ?: 15) }
                SyncScheduler.ensurePeriodic(context)
            },
            onDismiss = { dialog = null },
        )
    }
}

/**
 * A settings group that is collapsed by default so the screen stays short and
 * every section is visible at a glance. Tapping the header expands the rows with
 * a short animation; the chevron and its content description announce the state.
 */
@Composable
private fun CollapsibleSection(
    title: String,
    icon: ImageVector,
    defaultExpanded: Boolean = false,
    content: @Composable ColumnScope.() -> Unit,
) {
    var expanded by remember { mutableStateOf(defaultExpanded) }

    Column(modifier = Modifier.fillMaxWidth()) {
        ListItem(
            modifier = Modifier
                .fillMaxWidth()
                .clickable { expanded = !expanded },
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
            trailingContent = {
                Icon(
                    imageVector = if (expanded) {
                        Icons.Filled.KeyboardArrowUp
                    } else {
                        Icons.Filled.KeyboardArrowDown
                    },
                    contentDescription = if (expanded) "Collapse $title" else "Expand $title",
                    tint = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            },
        )
        AnimatedVisibility(visible = expanded) {
            Column(
                modifier = Modifier.fillMaxWidth(),
                content = content,
            )
        }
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
                text = "Badge preview",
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
            TextButton(onClick = onDismiss) { Text("Cancel") }
        },
    )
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
                text = mode.title,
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

private val ThemeMode.title: String
    get() = when (this) {
        ThemeMode.SYSTEM -> "System"
        ThemeMode.LIGHT -> "Light"
        ThemeMode.DARK -> "Dark"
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
        toast(context, "$label export saved")
    }.onFailure { error ->
        toast(context, "Export failed: ${error.message ?: "unknown error"}")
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
