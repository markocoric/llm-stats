package com.llmstats.android.notify

import android.Manifest
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Typeface
import android.text.Spannable
import android.text.SpannableString
import android.text.style.ForegroundColorSpan
import android.text.style.StyleSpan
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import com.llmstats.android.R
import com.llmstats.android.container
import com.llmstats.android.data.RenderState
import com.llmstats.android.data.SettingsStore
import com.llmstats.android.data.summaryOrNull
import com.llmstats.android.domain.AccountSummary
import com.llmstats.android.domain.ActiveAlert
import com.llmstats.android.domain.AlertRule
import com.llmstats.android.domain.AlertType
import com.llmstats.android.domain.Badge
import com.llmstats.android.domain.BudgetConfig
import com.llmstats.android.domain.Format
import com.llmstats.android.domain.ProviderCatalog
import com.llmstats.android.domain.Snapshot
import com.llmstats.android.domain.Summary
import com.llmstats.android.ui.MainActivity
import java.time.LocalDate
import java.time.ZoneId

/** One short row in the expanded notification. */
internal data class ExpandedRow(
    val label: String,
    val value: String,
    val provider: String = "",
    val warning: Boolean = false,
    val kind: RowKind = RowKind.ACCOUNT,
)

internal enum class RowKind { ACCOUNT, STATUS, MORE }

/** An alert rule whose conditions currently hold, paired with its account. */
internal data class TriggeredAlert(
    val account: AccountSummary,
    val rule: AlertRule,
)

/**
 * Result of choosing between server-evaluated and locally evaluated alerts.
 *
 * Exactly one list is non-empty in normal use: when the server includes
 * `active_alerts`, those are authoritative and local rules are skipped.
 */
internal data class AlertEvaluation(
    val serverAlerts: List<ActiveAlert>,
    val localAlerts: List<TriggeredAlert>,
)

/**
 * The persistent badge notification.
 *
 * Rules worth stating, because each one is a bug if forgotten:
 *
 *  - The collapsed row carries the exact badge string. Android cannot draw text in
 *    the status bar, so this row is the closest honest equivalent to the menu bar.
 *  - `setSilent` + `onlyAlertOnce` + `IMPORTANCE_LOW`: an update never buzzes.
 *  - `setOngoing(true)` is still swipeable since Android 14. The delete intent
 *    records the dismissal and, unless the user disabled "pin badge", reposts.
 *  - The expanded body uses [NotificationCompat.InboxStyle]: one short line per
 *    account with a bold label and a provider-coloured dot. A `BigTextStyle` full
 *    of ` · ` separators wrapped into a dozen unreadable visual lines on the
 *    device; InboxStyle is the platform pattern for a list.
 */
object QuotaNotifier {

    const val BADGE_ID = 1001

    private const val TAG = "QuotaNotifier"

    /** InboxStyle shows ~7 lines; leave room for the "+N more" line. */
    private const val MAX_INBOX_LINES = 6

    private const val SEPARATOR = " · "

    private const val DAY_MILLIS = 24L * 60 * 60 * 1000

    /** Dashboard `--warn`, readable on both light and dark notification shades. */
    private const val WARN_COLOR = 0xFFF59E0B.toInt()

    fun render(context: Context, state: RenderState) {
        val manager = NotificationManagerCompat.from(context)
        if (!Channels.canPost(context)) return

        val settings = context.container.settings
        val summary = state.summaryOrNull

        if (state is RenderState.NotConfigured) {
            // Nothing configured yet: a placeholder badge would be noise.
            manager.cancel(BADGE_ID)
            return
        }

        val badge = summary?.let { badgeFor(settings, it) }
        val collapsed = badge ?: statusWord(state)
        val collapsedDetail = summary?.let { summaryLine(it) } ?: statusWord(state)
        val rows = expandedRows(state, summary)
        val style = inboxStyle(collapsed, collapsedDetail, rows)

        val notification = NotificationCompat.Builder(context, Channels.BADGE)
            .setSmallIcon(R.drawable.ic_stat_quota)
            .setContentTitle(collapsed)
            .setContentText(collapsedDetail)
            .setStyle(style)
            .setPriority(NotificationCompat.PRIORITY_LOW)
            .setCategory(NotificationCompat.CATEGORY_STATUS)
            .setOngoing(true)
            .setSilent(true)
            .setShowWhen(false)
            .setOnlyAlertOnce(true)
            .setColor(ProviderCatalog.accent(pinnedProvider(settings, summary)))
            .setContentIntent(openAppIntent(context))
            .setDeleteIntent(dismissalIntent(context))
            .addAction(
                R.drawable.ic_stat_quota,
                "Refresh",
                actionIntent(context, BadgeActionReceiver.ACTION_REFRESH, requestCode = 1),
            )
            .build()

        // The guard sits next to the call on purpose: the user can revoke the
        // permission at any moment, and a SecurityException from a status badge
        // would crash the worker. `runCatching` covers the residual race.
        if (ContextCompat.checkSelfPermission(
                context,
                Manifest.permission.POST_NOTIFICATIONS,
            ) != PackageManager.PERMISSION_GRANTED
        ) {
            return
        }
        runCatching { manager.notify(BADGE_ID, notification) }
            .onFailure { android.util.Log.w(TAG, "badge publish failed", it) }

        AlertNotifier.evaluate(context, state, summary)
    }

    /** Cancels the badge, e.g. after sign-out. */
    fun hide(context: Context) {
        NotificationManagerCompat.from(context).cancel(BADGE_ID)
    }

    /**
     * Evaluates the configured smart alert rules and posts one notification per
     * rule that fires. Returns the rules with their new [AlertRule.lastTriggeredAt]
     * so the caller can persist them.
     *
     * Rules that cannot post (permission revoked) are not marked as triggered, so
     * they retry on the next sync instead of being silently swallowed.
     */
    fun checkAlerts(
        context: Context,
        summary: Summary,
        rules: List<AlertRule>,
        budgets: List<BudgetConfig> = emptyList(),
        now: Long = System.currentTimeMillis(),
    ): List<AlertRule> {
        if (!Channels.canPost(context)) return emptyList()
        if (budgets.isNotEmpty() || summary.budgetAlerts.isNotEmpty()) {
            BudgetChecker.notifyExceeded(context, summary, budgets)
        }
        val evaluation = evaluateAlerts(summary, rules, now)
        if (evaluation.serverAlerts.isNotEmpty()) {
            notifyServerAlerts(context, summary, evaluation.serverAlerts)
            return emptyList()
        }
        val triggered = evaluation.localAlerts
        if (triggered.isEmpty()) return emptyList()

        for (alert in triggered) {
            AlertNotifier.postRuleAlert(context, alert.account, alert.rule)
        }
        return triggered.map { it.rule }
    }

    /**
     * Prefers the server's `active_alerts` when present; older servers omit the
     * field and fall back to local rule evaluation.
     */
    internal fun evaluateAlerts(
        summary: Summary,
        rules: List<AlertRule>,
        now: Long,
    ): AlertEvaluation {
        if (summary.activeAlerts.isNotEmpty()) {
            return AlertEvaluation(serverAlerts = summary.activeAlerts, localAlerts = emptyList())
        }
        return AlertEvaluation(
            serverAlerts = emptyList(),
            localAlerts = triggeredAlerts(summary, rules, now),
        )
    }

    private fun notifyServerAlerts(
        context: Context,
        summary: Summary,
        alerts: List<ActiveAlert>,
    ) {
        val store = context.container.alertLog
        val today = LocalDate.now(ZoneId.systemDefault()).toString()
        for (alert in alerts) {
            val key = "server:${alert.ruleId}"
            if (store.alertedOn(key, today)) continue
            val account = summary.accounts.firstOrNull { it.id == alert.accountId } ?: continue
            AlertNotifier.postServerAlert(context, account, alert)
            store.markAlerted(key, today)
        }
    }

    /**
     * Pure evaluation of all enabled rules against a fresh summary.
     *
     * Quota rules are re-armed by a 24-hour cooldown after firing, which keeps a
     * 15-minute poll from buzzing 96 times a day while a quota sits at its
     * threshold.
     */
    internal fun triggeredAlerts(
        summary: Summary,
        rules: List<AlertRule>,
        now: Long,
    ): List<TriggeredAlert> {
        val triggered = mutableListOf<TriggeredAlert>()

        for (account in summary.accounts) {
            if (!account.enabled) continue
            val snapshot = account.latest ?: continue
            if (!snapshot.isOK) continue

            val accountRules = rules.filter { it.accountId == account.id && it.enabled }
            for (rule in accountRules) {
                if (!shouldTrigger(rule, snapshot, now)) continue
                triggered += TriggeredAlert(account, rule.copy(lastTriggeredAt = now))
            }
        }
        return triggered
    }

    @Suppress("DEPRECATION")
    private fun shouldTrigger(rule: AlertRule, snapshot: Snapshot, now: Long): Boolean {
        val lastTriggered = rule.lastTriggeredAt ?: 0L
        val elapsed = now - lastTriggered

        return when (rule.type) {
            AlertType.PERCENT_THRESHOLD -> {
                val remaining = snapshot.remaining ?: return false
                val limit = snapshot.limitTotal ?: return false
                if (!remaining.isFinite() || !limit.isFinite() || limit <= 0.0) return false
                val percent = (remaining / limit) * 100.0
                percent <= rule.threshold && elapsed >= DAY_MILLIS
            }

            AlertType.QUOTA_EXHAUSTED -> {
                val remaining = snapshot.remaining ?: return false
                remaining <= 0.0 && elapsed >= DAY_MILLIS
            }

            // Legacy summary rules are no longer offered or scheduled.
            AlertType.DAILY_SUMMARY, AlertType.WEEKLY_SUMMARY -> false

            // Budgets are evaluated by BudgetChecker, which needs the budget
            // amount; the quota path must not fire them.
            AlertType.BUDGET_EXCEEDED -> false
        }
    }

    /**
     * Builds the expanded rows. Pure Kotlin (no Android text classes) so the
     * ordering, cap and content rules stay cheap to unit-test on the JVM.
     */
    internal fun expandedRows(state: RenderState, summary: Summary?): List<ExpandedRow> {
        if (summary == null) {
            return listOf(ExpandedRow(statusWord(state), "", kind = RowKind.STATUS))
        }

        val rows = mutableListOf<ExpandedRow>()
        statusMessage(state)?.let {
            rows += ExpandedRow(it, "", kind = RowKind.STATUS)
        }

        val ordered = summary.accounts.sortedWith(
            compareByDescending<AccountSummary> { it.isWarning }
                .thenBy { it.sortOrder }
                .thenBy { it.label },
        )

        for (account in ordered.take(MAX_INBOX_LINES)) rows += accountRow(account)
        if (ordered.size > MAX_INBOX_LINES) {
            rows += ExpandedRow(
                "+${ordered.size - MAX_INBOX_LINES} more",
                "",
                kind = RowKind.MORE,
            )
        }
        return rows
    }

    /**
     * Plain-text rendering of the same rows, kept for tests and diagnostics.
     * The actual notification uses [inboxStyle], which adds spans for colour and
     * bold weight; this function must not be used as the notification style.
     */
    internal fun expandedSummary(state: RenderState, summary: Summary?): String =
        expandedRows(state, summary).joinToString("\n") { row ->
            if (row.value.isBlank()) row.label else "${row.label}  ${row.value}"
        }

    private fun accountRow(account: AccountSummary): ExpandedRow {
        val snapshot = account.latest
        val value = when {
            snapshot == null -> "no data"
            !snapshot.isOK -> "error"
            else -> buildString {
                append(snapshot.remaining?.let { Format.value(it, snapshot.unit) } ?: "—")
                // Only percentage windows, short numbers, no labels: the expanded
                // notification is a list to scan, not the full status screen.
                val windows = snapshot.windows
                    .filter { it.unit == "PERCENT" }
                    .mapNotNull { it.remaining?.let { remaining -> Format.percent(remaining) } }
                    .take(2)
                if (windows.isNotEmpty()) {
                    append("  ·  ")
                    append(windows.joinToString(" · "))
                }
            }
        }
        return ExpandedRow(
            label = account.label.ifBlank { ProviderCatalog.title(account.provider) },
            value = value,
            provider = account.provider,
            warning = account.isWarning,
        )
    }

    /** One `InboxStyle` line: coloured dot, bold label, plain value. */
    private fun rowSpan(row: ExpandedRow): CharSequence {
        val prefix = when {
            row.warning -> "⚠ "
            row.kind != RowKind.ACCOUNT -> "  "
            else -> "● "
        }
        val text = prefix + row.label +
            if (row.value.isBlank()) "" else "   " + row.value
        val spanned = SpannableString(text)

        if (row.kind == RowKind.ACCOUNT) {
            val dotColor = if (row.warning) WARN_COLOR else ProviderCatalog.accent(row.provider)
            spanned.setSpan(
                ForegroundColorSpan(dotColor),
                0,
                prefix.length,
                Spannable.SPAN_EXCLUSIVE_EXCLUSIVE,
            )
            spanned.setSpan(
                StyleSpan(Typeface.BOLD),
                prefix.length,
                prefix.length + row.label.length,
                Spannable.SPAN_EXCLUSIVE_EXCLUSIVE,
            )
        }
        if (row.warning && row.value.isNotBlank()) {
            spanned.setSpan(
                ForegroundColorSpan(WARN_COLOR),
                prefix.length + row.label.length,
                text.length,
                Spannable.SPAN_EXCLUSIVE_EXCLUSIVE,
            )
        }
        return spanned
    }

    private fun inboxStyle(
        title: CharSequence,
        summaryText: String,
        rows: List<ExpandedRow>,
    ): NotificationCompat.InboxStyle {
        val style = NotificationCompat.InboxStyle()
            .setBigContentTitle(title)
            .setSummaryText(summaryText)
        for (row in rows) style.addLine(rowSpan(row))
        return style
    }

    /** Compact second line for the collapsed row and InboxStyle summary. */
    internal fun summaryLine(summary: Summary): String {
        val parts = mutableListOf<String>()
        val count = summary.accounts.size
        parts += if (count == 1) "1 account" else "$count accounts"
        for ((code, total) in summary.totalsByCurrency.toSortedMap()) {
            if (total.isFinite() && total > 0) parts += Format.compactCurrency(total, code)
        }
        parts += "synced " + Format.relative(summary.generatedAt)
        return parts.joinToString(SEPARATOR)
    }

    private fun statusMessage(state: RenderState): String? = when (state) {
        is RenderState.Reauth -> "Token rejected — open the app"
        is RenderState.Unreachable -> "Offline: ${state.reason}"
        is RenderState.Invalid -> "Server response unusable: ${state.detail}"
        is RenderState.Stale -> "Not updated: ${state.detail}"
        else -> null
    }

    private fun statusWord(state: RenderState): String = when (state) {
        is RenderState.Reauth -> "Token rejected"
        is RenderState.Unreachable -> "Offline"
        is RenderState.Invalid -> "Bad response"
        is RenderState.Stale -> "Not updated"
        RenderState.NotConfigured -> "Set up server"
        RenderState.Empty -> "No accounts"
        else -> "No data"
    }

    private fun badgeFor(settings: SettingsStore, summary: Summary): String? =
        Badge.value(
            mode = settings.mode,
            summary = summary,
            preferredProvider = settings.current.preferredProvider,
            preferredAccountId = settings.current.preferredAccountId,
        )

    private fun pinnedProvider(settings: SettingsStore, summary: Summary?): String {
        settings.current.preferredProvider.takeIf { it.isNotBlank() }?.let { return it }

        val account = summary?.accounts?.firstOrNull {
            it.id == settings.current.preferredAccountId
        }
        return account?.provider
            ?: summary?.accounts?.firstOrNull()?.provider
            ?: "ollama"
    }

    private fun openAppIntent(context: Context): PendingIntent = PendingIntent.getActivity(
        context,
        0,
        Intent(context, MainActivity::class.java).apply {
            flags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP
        },
        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )

    private fun dismissalIntent(context: Context): PendingIntent =
        actionIntent(context, BadgeActionReceiver.ACTION_DISMISSED, requestCode = 2)

    private fun actionIntent(context: Context, action: String, requestCode: Int): PendingIntent {
        val intent = Intent(context, BadgeActionReceiver::class.java).setAction(action)
        return PendingIntent.getBroadcast(
            context,
            requestCode,
            intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
    }
}
