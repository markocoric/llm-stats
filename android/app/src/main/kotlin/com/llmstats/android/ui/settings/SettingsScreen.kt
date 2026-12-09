package com.llmstats.android.ui.settings

import android.content.Context
import android.content.Intent
import android.os.Build
import android.provider.Settings
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.RadioButton
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.core.app.NotificationManagerCompat
import com.llmstats.android.BuildConfig
import com.llmstats.android.data.SettingsStore
import com.llmstats.android.data.SummaryRepository
import com.llmstats.android.data.TokenStore
import com.llmstats.android.domain.Badge
import com.llmstats.android.domain.Format
import com.llmstats.android.domain.BadgeMode
import com.llmstats.android.domain.ProviderCatalog
import com.llmstats.android.domain.Summary
import com.llmstats.android.data.summaryOrNull
import com.llmstats.android.notify.QuotaNotifier
import com.llmstats.android.sync.SyncScheduler

/**
 * Configuration for the badge and the connection.
 *
 * Every change repaints the badge immediately: waiting up to 15 minutes to see the
 * effect of picking a different account is indistinguishable from a broken app.
 */
@Composable
fun SettingsScreen(
    repository: SummaryRepository,
    settings: SettingsStore,
    onBack: () -> Unit,
    onReconfigure: () -> Unit,
) {
    val context = LocalContext.current
    val state by repository.state.collectAsState()
    val summary = state.summaryOrNull
    val current = settings.current

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .verticalScroll(rememberScrollState())
            .padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Text("Badge", style = MaterialTheme.typography.titleMedium)

        Picker(
            label = "What to show",
            options = BadgeMode.entries.map { it.storageKey to it.title },
            selected = settings.mode.storageKey,
        ) { key ->
            settings.update { it.copy(badgeMode = key) }
            repaint(context, repository)
        }

        if (settings.mode == BadgeMode.PREFERRED_PROVIDER) {
            val providers = buildList {
                add("" to "None")
                summary?.accounts?.map { it.provider }?.distinct()?.sorted()?.forEach {
                    add(it to ProviderCatalog.title(it))
                }
            }
            Picker(
                label = "Preferred provider",
                options = providers,
                selected = current.preferredProvider,
            ) { value ->
                settings.update { it.copy(preferredProvider = value) }
                repaint(context, repository)
            }
        }

        if (settings.mode == BadgeMode.ACCOUNT) {
            val accounts = buildList {
                add("" to "None")
                summary?.accounts?.forEach { add(it.id to it.label) }
            }
            Picker(
                label = "Preferred account",
                options = accounts,
                selected = current.preferredAccountId,
            ) { value ->
                settings.update { it.copy(preferredAccountId = value) }
                repaint(context, repository)
            }
        }

        previewBadge(settings, summary)?.let {
            Text(
                text = "Badge preview: $it",
                style = MaterialTheme.typography.bodyMedium,
            )
        }

        Text("Sync", style = MaterialTheme.typography.titleMedium)

        Picker(
            label = "Interval",
            options = SettingsStore.allowedIntervals.map {
                it.toString() to "$it min (platform minimum is 15)"
            },
            selected = current.intervalMinutes.toString(),
        ) { value ->
            settings.update { it.copy(intervalMinutes = value.toIntOrNull() ?: 15) }
            SyncScheduler.ensurePeriodic(context)
        }
        Text(
            text = "The server re-polls providers every 5 minutes; the badge is at " +
                "worst that plus this interval old. Exact freshness is not claimed " +
                "because Android defers background work to save battery.",
            style = MaterialTheme.typography.bodySmall,
        )

        Text("Notifications", style = MaterialTheme.typography.titleMedium)

        ToggleRow(
            title = "Warning alerts",
            subtitle = "One notice per account per day when it drops below its threshold.",
            checked = current.alertsEnabled,
        ) { enabled -> settings.update { it.copy(alertsEnabled = enabled) } }

        ToggleRow(
            title = "Keep the badge (pin)",
            subtitle = "Android lets you swipe away even a permanent notification, so " +
                "this puts it straight back. After three quick swipes it stops until " +
                "the next sync, so insisting still works.",
            checked = current.repinAfterDismissal,
        ) { enabled -> settings.update { it.copy(repinAfterDismissal = enabled) } }

        if (!NotificationManagerCompat.from(context).areNotificationsEnabled()) {
            Text(
                text = "Notifications are disabled for this app, so the badge cannot " +
                    "appear at all.",
                color = MaterialTheme.colorScheme.error,
                style = MaterialTheme.typography.bodySmall,
            )
            Button(onClick = { openNotificationSettings(context) }) {
                Text("Open notification settings")
            }
        }

        if (!isIgnoringBatteryOptimizations(context)) {
            Text(
                text = "Battery optimisation can delay or stop sync on aggressive " +
                    "devices (Xiaomi, Huawei, Samsung). If the badge goes stale, " +
                    "allow llm-stats to run in the background.",
                style = MaterialTheme.typography.bodySmall,
            )
            Button(onClick = { openBatterySettings(context) }) {
                Text("Disable battery optimisation")
            }
        }

        Text("Connection", style = MaterialTheme.typography.titleMedium)

        Text(
            text = "Server: " + current.serverUrl.ifBlank { "not set" } +
                " · token stored in the Android Keystore",
            style = MaterialTheme.typography.bodySmall,
        )
        Text(
            text = "App ${BuildConfig.VERSION_NAME} · " +
                "last sync ${Format.relative(summary?.generatedAt.orEmpty())}",
            style = MaterialTheme.typography.bodySmall,
        )

        Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Button(onClick = onReconfigure) { Text("Change server") }
            TextButton(onClick = { repository.signOut() }) { Text("Sign out") }
        }

        Button(onClick = onBack, modifier = Modifier.padding(top = 8.dp)) {
            Text("Back to status")
        }
    }
}

/**
 * Option list built from stable Material 3 primitives.
 *
 * `ExposedDropdownMenuBox`/`MenuAnchorType` are experimental in the pinned
 * material3 version, and an API that can change shape under us is a bad basis for
 * the screen that configures the badge. Radio rows are stable, keyboard/TalkBack
 * accessible, and show every option without a popup.
 */
@Composable
private fun Picker(
    label: String,
    options: List<Pair<String, String>>,
    selected: String,
    onSelect: (String) -> Unit,
) {
    Column {
        Text(
            text = label,
            style = MaterialTheme.typography.labelLarge,
            modifier = Modifier.padding(bottom = 4.dp),
        )
        for ((value, title) in options) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .clickable { onSelect(value) }
                    .padding(vertical = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                RadioButton(selected = value == selected, onClick = { onSelect(value) })
                Spacer(modifier = Modifier.width(8.dp))
                Text(title, style = MaterialTheme.typography.bodyMedium)
            }
        }
    }
}

@Composable
private fun ToggleRow(
    title: String,
    subtitle: String,
    checked: Boolean,
    onChange: (Boolean) -> Unit,
) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(modifier = Modifier.weight(1f)) {
            Text(title, style = MaterialTheme.typography.bodyLarge)
            Text(
                text = subtitle,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        Switch(checked = checked, onCheckedChange = onChange)
    }
}

private fun previewBadge(settings: SettingsStore, summary: Summary?): String? {
    summary ?: return null
    return Badge.value(
        mode = settings.mode,
        summary = summary,
        preferredProvider = settings.current.preferredProvider,
        preferredAccountId = settings.current.preferredAccountId,
    )
}

/** Applies a badge-affecting change without waiting for the next sync. */
private fun repaint(context: Context, repository: SummaryRepository) {
    QuotaNotifier.render(context, repository.current)
}

private fun openNotificationSettings(context: Context) {
    // ACTION_APP_NOTIFICATION_SETTINGS is API 26, which is this app's minSdk.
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
        context.startActivity(
            Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS),
        )
    }
}
