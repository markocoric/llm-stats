package com.llmstats.android.widget

import android.content.Context
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.glance.Button
import androidx.glance.GlanceId
import androidx.glance.GlanceModifier
import androidx.glance.GlanceTheme
import androidx.glance.action.ActionParameters
import androidx.glance.action.actionStartActivity
import androidx.glance.action.clickable
import androidx.glance.appwidget.GlanceAppWidget
import androidx.glance.appwidget.GlanceAppWidgetManager
import androidx.glance.appwidget.SizeMode
import androidx.glance.appwidget.action.ActionCallback
import androidx.glance.appwidget.action.actionRunCallback
import androidx.glance.appwidget.cornerRadius
import androidx.glance.appwidget.provideContent
import androidx.glance.appwidget.updateAll
import androidx.glance.background
import androidx.glance.layout.Alignment
import androidx.glance.layout.Box
import androidx.glance.layout.Column
import androidx.glance.layout.Row
import androidx.glance.layout.Spacer
import androidx.glance.layout.fillMaxSize
import androidx.glance.layout.fillMaxWidth
import androidx.glance.layout.height
import androidx.glance.layout.padding
import androidx.glance.layout.size
import androidx.glance.layout.width
import androidx.glance.text.FontWeight
import androidx.glance.text.Text
import androidx.glance.text.TextStyle
import androidx.glance.unit.ColorProvider
import com.llmstats.android.R
import com.llmstats.android.container
import com.llmstats.android.data.RenderState
import com.llmstats.android.data.summaryOrNull
import com.llmstats.android.domain.AccountSummary
import com.llmstats.android.domain.Badge
import com.llmstats.android.domain.BadgeMode
import com.llmstats.android.domain.Format
import com.llmstats.android.domain.ProviderCatalog
import com.llmstats.android.domain.Summary
import com.llmstats.android.sync.SyncScheduler
import com.llmstats.android.ui.MainActivity

/** Which home-screen layout fits the widget's current size. */
internal enum class WidgetLayout {
    Compact,
    Provider,
    Full,
}

/**
 * Classifies the exact widget size reported by the launcher.
 *
 * A 2x1 cell is roughly 110dp wide and one cell tall, a 3x1 cell is wider but
 * still one cell tall, and the 4x3 placement is both wide and at least two cells
 * tall. The thresholds sit between those buckets so a resize picks the matching
 * layout without relying on launcher-specific exact dimensions.
 */
internal fun layoutForSize(size: DpSize?): WidgetLayout = when {
    size == null -> WidgetLayout.Compact
    size.height >= FULL_MIN_HEIGHT && size.width >= WIDE_MIN_WIDTH -> WidgetLayout.Full
    size.width >= WIDE_MIN_WIDTH -> WidgetLayout.Provider
    else -> WidgetLayout.Compact
}

private val FULL_MIN_HEIGHT = 100.dp
private val WIDE_MIN_WIDTH = 160.dp

/**
 * Home-screen widget with three layouts driven by the same cached summary as the
 * notification and Quick Settings tile.
 *
 * The widget never performs its own network request: [SyncWorker] pushes state
 * into every placed instance after a sync, and the refresh action only enqueues
 * work and repaints from the current cache.
 */
class QuotaWidget : GlanceAppWidget() {

    override val sizeMode: SizeMode = SizeMode.Exact

    override suspend fun provideGlance(context: Context, id: GlanceId) {
        val container = context.container
        val settings = container.settings
        val state = container.repository.current
        val summary = state.summaryOrNull
        val prefs = settings.current

        val size = runCatching {
            GlanceAppWidgetManager(context).getAppWidgetSizes(id).firstOrNull()
        }.getOrNull()
        val layout = layoutForSize(size)

        val badgeText = summary?.let {
            widgetBadgeText(
                state = state,
                summary = it,
                mode = settings.mode,
                preferredProvider = prefs.preferredProvider,
                preferredAccountId = prefs.preferredAccountId,
            )
        } ?: context.getString(widgetStatusRes(state))
        val provider = widgetProviderName(
            summary = summary,
            mode = settings.mode,
            preferredProvider = prefs.preferredProvider,
            preferredAccountId = prefs.preferredAccountId,
        )
        val trend = widgetTrend(
            summary = summary,
            mode = settings.mode,
            preferredProvider = prefs.preferredProvider,
            preferredAccountId = prefs.preferredAccountId,
        )
        val topAccounts = widgetTopAccounts(summary)

        provideContent {
            GlanceTheme {
                when (layout) {
                    WidgetLayout.Compact -> CompactBadgeLayout(badgeText)
                    WidgetLayout.Provider -> BadgeWithProviderLayout(
                        badgeText = badgeText,
                        provider = provider,
                        trend = trend,
                    )

                    WidgetLayout.Full -> FullWidgetLayout(
                        badgeText = badgeText,
                        topAccounts = topAccounts,
                        title = context.getString(R.string.app_name),
                        emptyText = context.getString(R.string.state_no_accounts),
                        refreshText = context.getString(R.string.action_refresh),
                    )
                }
            }
        }
    }

    companion object {
        /** Repaints every placed instance; safe when no widget exists. */
        suspend fun refreshNow(context: Context) {
            runCatching { QuotaWidget().updateAll(context) }
                .onFailure { android.util.Log.w("QuotaWidget", "widget refresh failed", it) }
        }
    }
}

internal fun widgetBadgeText(
    state: RenderState,
    summary: Summary?,
    mode: BadgeMode,
    preferredProvider: String,
    preferredAccountId: String,
): String = summary?.let {
    Badge.value(
        mode = mode,
        summary = it,
        preferredProvider = preferredProvider,
        preferredAccountId = preferredAccountId,
    )
} ?: widgetStatusWord(state)

internal fun widgetStatusWord(state: RenderState): String = when (state) {
    RenderState.NotConfigured -> "Set up server"
    is RenderState.Reauth -> "Token rejected"
    is RenderState.Unreachable -> "Offline"
    is RenderState.Invalid -> "Bad data"
    RenderState.Empty -> "No accounts"
    else -> "No data"
}

private fun widgetStatusRes(state: RenderState): Int = when (state) {
    RenderState.NotConfigured -> R.string.widget_state_not_configured
    is RenderState.Reauth -> R.string.widget_state_reauth
    is RenderState.Unreachable -> R.string.widget_state_unreachable
    is RenderState.Invalid -> R.string.widget_state_invalid
    RenderState.Empty -> R.string.widget_state_empty
    else -> R.string.widget_state_no_data
}

internal fun widgetProviderKey(
    summary: Summary?,
    mode: BadgeMode,
    preferredProvider: String,
    preferredAccountId: String,
): String? {
    if (summary == null) return null
    Badge.pinnedProvider(
        mode = mode,
        summary = summary,
        preferredProvider = preferredProvider,
        preferredAccountId = preferredAccountId,
    )?.takeIf { it.isNotBlank() }?.let { return it }

    return summary.accounts.firstOrNull { it.id == preferredAccountId }
        ?.provider
        ?.takeIf { it.isNotBlank() }
        ?: summary.accounts.firstOrNull()?.provider?.takeIf { it.isNotBlank() }
}

internal fun widgetProviderName(
    summary: Summary?,
    mode: BadgeMode,
    preferredProvider: String,
    preferredAccountId: String,
): String = widgetProviderKey(summary, mode, preferredProvider, preferredAccountId)
    ?.let { ProviderCatalog.title(it) }
    ?: "LLM Stats"

/**
 * Derives the compact trend arrow from the only signal in the summary: a
 * warning or failed latest snapshot means the quota is trending down, otherwise
 * it is healthy. The summary carries a single snapshot, so there is no previous
 * value to diff against.
 */
internal fun widgetTrend(
    summary: Summary?,
    mode: BadgeMode,
    preferredProvider: String,
    preferredAccountId: String,
): String {
    if (summary == null) return "↑"
    val provider = widgetProviderKey(summary, mode, preferredProvider, preferredAccountId)
    val account = summary.accounts.firstOrNull { it.provider == provider }
        ?: summary.accounts.firstOrNull { it.id == preferredAccountId }
    val declining = summary.hasWarnings ||
        account?.isWarning == true ||
        account?.latest?.let { !it.isOK } == true
    return if (declining) "↓" else "↑"
}

internal fun widgetTopAccounts(summary: Summary?): List<AccountSummary> =
    summary?.accounts.orEmpty()
        .sortedWith(
            compareByDescending<AccountSummary> { it.isWarning }
                .thenBy { it.sortOrder }
                .thenBy { it.label },
        )
        .take(MAX_WIDGET_ACCOUNTS)

internal fun accountRemainingText(account: AccountSummary): String {
    val snapshot = account.latest ?: return "N/A"
    if (!snapshot.isOK) return "N/A"
    val remaining = snapshot.remaining ?: return "N/A"
    return Format.value(remaining, snapshot.unit)
}

private const val MAX_WIDGET_ACCOUNTS = 3

private val CardBackground = ColorProvider(Color(0xFF111A2F))
private val InkColor = ColorProvider(Color.White)
private val MutedColor = ColorProvider(Color(0xFF94A3B8))
private val UpColor = ColorProvider(Color(0xFF22C55E))
private val DownColor = ColorProvider(Color(0xFFEF4444))

@Composable
private fun CompactBadgeLayout(badgeText: String) {
    Row(
        modifier = GlanceModifier
            .fillMaxSize()
            .background(CardBackground)
            .padding(8.dp)
            .clickable(actionStartActivity<MainActivity>()),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            text = badgeText,
            style = TextStyle(
                fontSize = 14.sp,
                fontWeight = FontWeight.Bold,
                color = InkColor,
            ),
        )
    }
}

@Composable
private fun BadgeWithProviderLayout(badgeText: String, provider: String, trend: String) {
    val accent = widgetProviderAccent(provider)
    Row(
        modifier = GlanceModifier
            .fillMaxSize()
            .background(CardBackground)
            .padding(12.dp)
            .clickable(actionStartActivity<MainActivity>()),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(
            modifier = GlanceModifier
                .size(8.dp)
                .background(ColorProvider(Color(accent)))
                .cornerRadius(4.dp),
            content = {},
        )
        Spacer(GlanceModifier.width(8.dp))

        Column(modifier = GlanceModifier.defaultWeight()) {
            Text(
                text = badgeText,
                style = TextStyle(
                    fontSize = 16.sp,
                    fontWeight = FontWeight.Bold,
                    color = InkColor,
                ),
            )
            Text(
                text = provider,
                style = TextStyle(
                    fontSize = 12.sp,
                    color = MutedColor,
                ),
            )
        }

        Spacer(GlanceModifier.width(8.dp))

        Text(
            text = trend,
            style = TextStyle(
                fontSize = 14.sp,
                color = if (trend == "↑") UpColor else DownColor,
            ),
        )
    }
}

@Composable
private fun FullWidgetLayout(
    badgeText: String,
    topAccounts: List<AccountSummary>,
    title: String,
    emptyText: String,
    refreshText: String,
) {
    Column(
        modifier = GlanceModifier
            .fillMaxSize()
            .background(CardBackground)
            .padding(16.dp)
            .clickable(actionStartActivity<MainActivity>()),
    ) {
        Row(
            modifier = GlanceModifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = title,
                style = TextStyle(
                    fontSize = 18.sp,
                    fontWeight = FontWeight.Bold,
                    color = InkColor,
                ),
            )
            Spacer(GlanceModifier.defaultWeight())
            Text(
                text = badgeText,
                style = TextStyle(
                    fontSize = 16.sp,
                    color = MutedColor,
                ),
            )
        }

        Spacer(GlanceModifier.height(12.dp))

        if (topAccounts.isEmpty()) {
            Text(
                text = emptyText,
                style = TextStyle(fontSize = 14.sp, color = MutedColor),
            )
        } else {
            for (account in topAccounts.take(MAX_WIDGET_ACCOUNTS)) {
                val label = account.label.ifBlank { ProviderCatalog.title(account.provider) }
                Row(
                    modifier = GlanceModifier
                        .fillMaxWidth()
                        .padding(vertical = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Box(
                        modifier = GlanceModifier
                            .size(6.dp)
                            .background(ColorProvider(Color(ProviderCatalog.accent(account.provider))))
                            .cornerRadius(3.dp),
                        content = {},
                    )
                    Spacer(GlanceModifier.width(8.dp))
                    Text(
                        text = label,
                        style = TextStyle(fontSize = 14.sp, color = InkColor),
                        modifier = GlanceModifier.defaultWeight(),
                    )
                    Text(
                        text = accountRemainingText(account),
                        style = TextStyle(fontSize = 14.sp, color = MutedColor),
                    )
                }
            }
        }

        Spacer(GlanceModifier.defaultWeight())

        Button(
            text = refreshText,
            onClick = actionRunCallback<RefreshAction>(),
        )
    }
}

/** Provider name to its catalog accent; unknown or generic labels fall back to grey. */
private fun widgetProviderAccent(providerName: String): Int {
    val key = ProviderCatalog.order.firstOrNull { ProviderCatalog.title(it) == providerName }
    return ProviderCatalog.accent(key.orEmpty())
}

/** Enqueues a sync and repaints the widget from the cached summary immediately. */
class RefreshAction : ActionCallback {
    override suspend fun onAction(
        context: Context,
        glanceId: GlanceId,
        parameters: ActionParameters,
    ) {
        SyncScheduler.syncNow(context)
        QuotaWidget.refreshNow(context)
    }
}
