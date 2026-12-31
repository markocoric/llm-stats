package com.llmstats.android.notify

import android.Manifest
import android.app.Notification
import android.content.pm.PackageManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.app.TaskStackBuilder
import androidx.core.content.ContextCompat
import com.llmstats.android.R
import com.llmstats.android.container
import com.llmstats.android.data.RenderState
import com.llmstats.android.data.summaryOrNull
import com.llmstats.android.domain.AccountSummary
import com.llmstats.android.domain.ActiveAlert
import com.llmstats.android.domain.AlertRule
import com.llmstats.android.domain.AlertType
import com.llmstats.android.domain.BudgetAlert
import com.llmstats.android.domain.Format
import com.llmstats.android.domain.ProviderCatalog
import com.llmstats.android.domain.warningSubject
import com.llmstats.android.domain.Summary
import com.llmstats.android.ui.MainActivity
import java.time.LocalDate
import java.time.ZoneId

/**
 * Warning notifications.
 *
 * Alerting is driven by the server's `is_warning` (which already scans every quota
 * window) and fires only on a `false → true` transition, with one notification per
 * account per day. Without the transition gate, a 15-minute poll would re-alert
 * 96 times a day on an account hovering at its threshold, which is how users end
 * up turning notifications off entirely.
 *
 * Recovery cancels the notification silently: a "you're fine now" buzz is noise.
 */
object AlertNotifier {

    /** Stable id per account, so an alert replaces itself instead of stacking. */
    private fun notificationId(account: AccountSummary): Int =
        2000 + (account.id.hashCode() and 0x3FFF)

    fun evaluate(context: Context, state: RenderState, summary: Summary?) {
        if (summary == null) return
        if (!context.container.settings.current.alertsEnabled) return
        if (!Channels.canPost(context)) return

        val manager = NotificationManagerCompat.from(context)
        val store = context.container.alertLog
        val today = LocalDate.now(ZoneId.systemDefault()).toString()

        for (account in summary.accounts) {
            if (!account.enabled) {
                manager.cancel(notificationId(account))
                store.recordState(account.id, false)
                continue
            }

            val previous = store.previousWarning(account.id)
            // First observation of this account is a baseline, not a transition. An
            // account already below its threshold when the app is installed must not
            // produce a heads-up — that is old news, not a new event.
            if (previous == null) {
                store.recordState(account.id, account.isWarning)
                // A notification left over from before a pm clear / reinstall must
                // not survive a baseline reading.
                manager.cancel(notificationId(account))
                continue
            }

            if (!account.isWarning) {
                manager.cancel(notificationId(account))
                store.clear(account.id)
                store.recordState(account.id, false)
                continue
            }

            store.recordState(account.id, true)
            if (previous || store.alertedOn(account.id, today)) continue
            if (state is RenderState.Stale || state is RenderState.Unreachable) continue

            post(context, manager, account)
            store.markAlerted(account.id, today)
        }
    }

    private fun post(
        context: Context,
        manager: NotificationManagerCompat,
        account: AccountSummary,
    ) {
        // Checked here rather than only in evaluate(): the MissingPermission
        // analysis (correctly) requires the guard to be visible next to the call
        // it protects, and the permission can be revoked between the two.
        if (ContextCompat.checkSelfPermission(
                context,
                Manifest.permission.POST_NOTIFICATIONS,
            ) != PackageManager.PERMISSION_GRANTED
        ) {
            return
        }
        val subject = account.warningSubject ?: "below the warning threshold"
        val body = "${ProviderCatalog.title(account.provider)} — $subject"

        val contentIntent = contentIntent(context, notificationId(account), account.id)

        val notification = NotificationCompat.Builder(context, Channels.ALERTS)
            .setSmallIcon(R.drawable.ic_stat_quota)
            .setContentTitle(account.label.ifBlank { ProviderCatalog.title(account.provider) })
            .setContentText(body)
            .setStyle(NotificationCompat.BigTextStyle().bigText(body))
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .setCategory(Notification.CATEGORY_REMINDER)
            .setColor(ProviderCatalog.accent(account.provider))
            .setContentIntent(contentIntent)
            .setAutoCancel(true)
            .build()

        // Same race as the badge: revoked between check and post must not crash.
        runCatching { manager.notify(notificationId(account), notification) }
    }

    /** Stable per-rule id, so the same alert replaces itself instead of stacking. */
    private fun ruleNotificationId(rule: AlertRule): Int =
        3000 + (rule.id.hashCode() and 0x3FFF)

    /**
     * Posts a notification for one configured smart alert rule. Kept separate
     * from [evaluate] so both the server-driven warning and client-side rules use
     * the same alerts channel and permission guard.
     */
    fun postRuleAlert(context: Context, account: AccountSummary, rule: AlertRule) {
        val provider = ProviderCatalog.title(account.provider)
        val title = account.label.ifBlank { provider }
        postAlertNotification(
            context = context,
            id = ruleNotificationId(rule),
            account = account,
            provider = account.provider,
            title = title,
            body = alertBody(account, rule),
        )
    }

    /** Posts one server-evaluated active alert using its pre-rendered message. */
    fun postServerAlert(context: Context, account: AccountSummary, alert: ActiveAlert) {
        val provider = ProviderCatalog.title(account.provider)
        postAlertNotification(
            context = context,
            id = 3000 + (alert.ruleId.hashCode() and 0x3FFF),
            account = account,
            provider = account.provider,
            title = account.label.ifBlank { provider },
            body = alert.message,
        )
    }

    /**
     * Posts a notification for an exceeded budget, using the same alerts
     * channel, permission guard and stable-id replacement as quota rules.
     */
    fun postBudgetAlert(context: Context, account: AccountSummary?, alert: BudgetAlert) {
        val provider = ProviderCatalog.title(alert.provider)
        val title = account?.label?.ifBlank { provider } ?: provider
        val body = alert.message.ifBlank {
            "$provider budget exceeded: " +
                "${Format.value(alert.spent, alert.currency)} / " +
                Format.value(alert.amount, alert.currency)
        }
        postAlertNotification(
            context = context,
            id = 4000 + (alert.provider.hashCode() and 0x3FFF),
            account = account,
            provider = alert.provider,
            title = title,
            body = body,
        )
    }

    private fun postAlertNotification(
        context: Context,
        id: Int,
        account: AccountSummary?,
        provider: String,
        title: String,
        body: String,
    ) {
        if (ContextCompat.checkSelfPermission(
                context,
                Manifest.permission.POST_NOTIFICATIONS,
            ) != PackageManager.PERMISSION_GRANTED
        ) {
            return
        }

        val manager = NotificationManagerCompat.from(context)
        val contentIntent = contentIntent(context, id, account?.id)

        val notification = NotificationCompat.Builder(context, Channels.ALERTS)
            .setSmallIcon(R.drawable.ic_stat_quota)
            .setContentTitle(title)
            .setContentText(body)
            .setStyle(NotificationCompat.BigTextStyle().bigText(body))
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .setCategory(Notification.CATEGORY_REMINDER)
            .setColor(ProviderCatalog.accent(provider))
            .setContentIntent(contentIntent)
            .setAutoCancel(true)
            .build()

        runCatching { manager.notify(id, notification) }
    }

    /**
     * Clicking an alert opens the app on the notified account's History screen.
     * The extras are consumed by [MainActivity] on both cold start and
     * `onNewIntent`, so a tap while the app is open still navigates.
     */
    private fun contentIntent(context: Context, requestCode: Int, accountId: String?): PendingIntent {
        val intent = Intent(context, MainActivity::class.java).apply {
            flags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP
            if (accountId != null) {
                putExtra(MainActivity.EXTRA_ACCOUNT_ID, accountId)
                putExtra(MainActivity.EXTRA_OPEN_HISTORY, true)
            }
        }
        val flags = PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        return TaskStackBuilder.create(context)
            .addNextIntentWithParentStack(intent)
            .getPendingIntent(requestCode, flags)
            ?: PendingIntent.getActivity(context, requestCode, intent, flags)
    }

    @Suppress("DEPRECATION")
    private fun alertBody(account: AccountSummary, rule: AlertRule): String {
        val provider = ProviderCatalog.title(account.provider)
        return when (rule.type) {
            AlertType.PERCENT_THRESHOLD ->
                "$provider — ${Format.value(rule.threshold, "PERCENT")} or less remaining"
            AlertType.QUOTA_EXHAUSTED -> "$provider — quota exhausted"
            AlertType.DAILY_SUMMARY, AlertType.WEEKLY_SUMMARY ->
                "$provider — summary alerts are no longer supported"
            AlertType.BUDGET_EXCEEDED -> "$provider — budget exceeded"
        }
    }
}

/**
 * Which accounts have already been alerted for which day.
 *
 * Stored on disk so a process death or reboot cannot restart an alert storm.
 */
/**
 * Which accounts have already been alerted for which day, and the last known
 * warning state per account.
 *
 * Stored on disk so a process death or reboot cannot restart an alert storm, and so
 * the first reading after an install is a baseline rather than a `false → true`
 * transition. Two separate files keep the formats simple and independent.
 */
class AlertLog(private val file: java.io.File) {

    private val lock = Any()
    private val stateFile = java.io.File(file.parentFile, file.name + ".state")

    private fun load(target: java.io.File = file): MutableMap<String, String> = runCatching {
        if (!target.isFile) return mutableMapOf()
        target.readLines()
            .mapNotNull { line ->
                val parts = line.split('=', limit = 2)
                if (parts.size == 2) parts[0] to parts[1] else null
            }
            .toMap()
            .toMutableMap()
    }.getOrDefault(mutableMapOf())

    fun alertedOn(accountId: String, day: String): Boolean = synchronized(lock) {
        load()[accountId] == day
    }

    fun markAlerted(accountId: String, day: String) = synchronized(lock) {
        val map = load()
        map[accountId] = day
        write(map)
    }

    fun clear(accountId: String) = synchronized(lock) {
        val map = load()
        if (map.remove(accountId) != null) write(map)
    }

    /** Last known `is_warning` value; null when this account has never been seen. */
    fun previousWarning(accountId: String): Boolean? = synchronized(lock) {
        load(stateFile)[accountId]?.toBooleanStrictOrNull()
    }

    fun recordState(accountId: String, warning: Boolean) = synchronized(lock) {
        val map = load(stateFile)
        if (map[accountId] != warning.toString()) {
            map[accountId] = warning.toString()
            write(map, stateFile)
        }
    }

    private fun write(map: Map<String, String>, target: java.io.File = file) {
        runCatching {
            target.parentFile?.mkdirs()
            target.writeText(map.entries.joinToString("\n") { "${it.key}=${it.value}" })
        }
    }
}
