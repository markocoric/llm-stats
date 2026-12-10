package com.llmstats.android.notify

import android.Manifest
import android.app.PendingIntent
import android.content.pm.PackageManager
import android.content.Context
import android.content.Intent
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import com.llmstats.android.R
import com.llmstats.android.container
import com.llmstats.android.data.RenderState
import com.llmstats.android.data.SettingsStore
import com.llmstats.android.domain.AccountSummary
import com.llmstats.android.domain.Badge
import com.llmstats.android.domain.Format
import com.llmstats.android.domain.ProviderCatalog
import com.llmstats.android.domain.QuotaWindow
import com.llmstats.android.domain.Summary
import com.llmstats.android.domain.planLabel
import com.llmstats.android.data.summaryOrNull
import com.llmstats.android.domain.warningSubject
import com.llmstats.android.ui.MainActivity

/**
 * The persistent badge notification.
 *
 * Rules worth stating, because each one is a bug if forgotten:
 *
 *  - The collapsed row carries the exact badge string. Android cannot draw text in
 *    the status bar, so this row is the closest honest equivalent to the menu bar.
 *  - `setSilent` + `onlyAlertOnce` + `IMPORTANCE_LOW`: an update never buzzes.
 *  - `setOngoing(true)` is still swipeable since Android 14. The delete intent
 *    records the dismissal and, unless the user enabled "pin badge", does not
 *    fight them — the number returns on the next sync.
 *  - Expanded text is capped with an explicit `+N more` line, because the server
 *    allows 64 accounts and BigTextStyle truncates silently.
 */
object QuotaNotifier {

    const val BADGE_ID = 1001

    private const val TAG = "QuotaNotifier"

    private const val MAX_LINES = 12
    private const val SEPARATOR = " · "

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
        val expanded = expandedSummary(settings, state, summary)
        // Collapsed second line is a real summary, not the first account's full row:
        // showing a single account there makes the shade look like it lost data.
        val collapsedDetail = summary?.let { summaryLine(it) } ?: expanded

        val notification = NotificationCompat.Builder(context, Channels.BADGE)
            .setSmallIcon(R.drawable.ic_stat_quota)
            .setContentTitle(collapsed)
            .setContentText(collapsedDetail)
            .setStyle(NotificationCompat.BigTextStyle().bigText(expanded))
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

    private fun badgeFor(settings: SettingsStore, summary: Summary): String? =
        Badge.value(
            mode = settings.mode,
            summary = summary,
            preferredProvider = settings.current.preferredProvider,
            preferredAccountId = settings.current.preferredAccountId,
        )

    /** Compact second line for the collapsed row. */
    private fun summaryLine(summary: Summary): String {
        val parts = mutableListOf<String>()
        val count = summary.accounts.size
        parts += if (count == 1) "1 account" else "$count accounts"
        for ((code, total) in summary.totalsByCurrency.toSortedMap()) {
            if (total.isFinite() && total > 0) parts += Format.compactCurrency(total, code)
        }
        parts += "synced " + Format.relative(summary.generatedAt)
        return parts.joinToString(SEPARATOR)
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

    private fun pinnedProvider(settings: SettingsStore, summary: Summary?): String {
        settings.current.preferredProvider.takeIf { it.isNotBlank() }?.let { return it }

        val account = summary?.accounts?.firstOrNull {
            it.id == settings.current.preferredAccountId
        }
        return account?.provider
            ?: summary?.accounts?.firstOrNull()?.provider
            ?: "ollama"
    }

    /** Expanded body: warning-first account lines, then totals and sync age. */
    internal fun expandedSummary(
        settings: SettingsStore,
        state: RenderState,
        summary: Summary?,
    ): String {
        if (summary == null) return statusWord(state)

        val lines = mutableListOf<String>()

        val statusLine = when (state) {
            is RenderState.Reauth -> "Token rejected — open the app"
            is RenderState.Unreachable -> "Offline: ${state.reason}"
            is RenderState.Invalid -> "Server response unusable: ${state.detail}"
            is RenderState.Stale -> "Not updated: ${state.detail}"
            else -> null
        }
        if (statusLine != null) lines += statusLine

        val ordered = summary.accounts
            .sortedWith(
                compareByDescending<AccountSummary> { it.isWarning }
                    .thenBy { it.sortOrder }
                    .thenBy { it.label },
            )

        for (account in ordered.take(MAX_LINES)) lines += accountLine(account)
        if (ordered.size > MAX_LINES) lines += "+${ordered.size - MAX_LINES} more"

        val footer = mutableListOf<String>()
        for ((code, total) in summary.totalsByCurrency.toSortedMap()) {
            if (total.isFinite() && total > 0) footer += Format.compactCurrency(total, code)
        }
        footer += "synced " + Format.relative(summary.generatedAt)
        lines += footer.joinToString(SEPARATOR)

        return lines.joinToString("\n")
    }

    private fun accountLine(account: AccountSummary): String {
        val snapshot = account.latest
        val value = if (snapshot == null || !snapshot.isOK) {
            "error"
        } else {
            snapshot.remaining?.let { Format.value(it, snapshot.unit) } ?: "—"
        }

        val windows = snapshot
            ?.windows
            ?.filter { it.unit == "PERCENT" }
            ?.mapNotNull { window -> window.remaining?.let { "${window.label} ${Format.percent(it)}" } }
            .orEmpty()

        val secondary = snapshot?.secondaryBalance?.let {
            Format.secondary(it, snapshot.secondaryLabel, snapshot.unit)
        }

        val parts = buildList {
            add(account.label.ifBlank { ProviderCatalog.title(account.provider) })
            add(value)
            if (windows.isNotEmpty()) add(windows.joinToString(SEPARATOR))
            if (secondary != null) add(secondary)
            account.planLabel?.let { add(it) }
            if (account.isWarning) add("⚠ " + (account.warningSubject ?: "below threshold"))
            resetNote(snapshot?.resetAt, snapshot?.windows)?.let { add(it) }
            if (!account.enabled) add("disabled")
        }
        return parts.joinToString(SEPARATOR)
    }

    /** Soonest reset among primary and windows — that is what a user acts on. */
    private fun resetNote(primaryReset: String?, windows: List<QuotaWindow>?): String? {
        val candidates = buildList {
            primaryReset?.let { add(it) }
            windows?.forEach { window -> window.resetAt?.let { add(it) } }
        }
        val soonest = candidates
            .minByOrNull { Format.dateFrom(it)?.epochSecond ?: Long.MAX_VALUE }
            ?: return null
        return Format.reset(soonest)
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
