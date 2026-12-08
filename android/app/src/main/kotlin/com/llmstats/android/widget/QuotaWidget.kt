package com.llmstats.android.widget

import android.content.Context
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.glance.ColorFilter
import androidx.glance.GlanceId
import androidx.glance.GlanceModifier
import androidx.glance.GlanceTheme
import androidx.glance.Image
import androidx.glance.ImageProvider
import androidx.glance.action.actionStartActivity
import androidx.glance.action.clickable
import androidx.glance.appwidget.GlanceAppWidget
import androidx.glance.appwidget.GlanceAppWidgetManager
import androidx.glance.appwidget.GlanceAppWidgetReceiver
import androidx.glance.appwidget.provideContent
import androidx.glance.layout.Column
import androidx.glance.layout.Row
import androidx.glance.layout.Spacer
import androidx.glance.layout.fillMaxSize
import androidx.glance.layout.fillMaxWidth
import androidx.glance.layout.padding
import androidx.glance.layout.width
import androidx.glance.text.FontWeight
import androidx.glance.text.Text
import androidx.glance.text.TextStyle
import androidx.glance.unit.ColorProvider
import com.llmstats.android.R
import com.llmstats.android.container
import com.llmstats.android.data.RenderState
import com.llmstats.android.domain.AccountSummary
import com.llmstats.android.domain.Badge
import com.llmstats.android.domain.Format
import com.llmstats.android.domain.Summary
import com.llmstats.android.data.summaryOrNull
import com.llmstats.android.ui.MainActivity
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch

/**
 * Home-screen widget.
 *
 * Renders the same `Badge.value` string as the notification and never makes its own
 * network call — the worker pushes state into it. Consistency between surfaces
 * matters more than one of them being a few minutes fresher.
 *
 * The provider XML declares a 30-minute `updatePeriodMillis`, which is the platform
 * maximum and only a safety net under the worker schedule.
 */
class QuotaWidget : GlanceAppWidget() {

    override suspend fun provideGlance(context: Context, id: GlanceId) {
        val container = context.container
        val settings = container.settings
        val state = container.repository.current
        val summary = state.summaryOrNull

        val badge = summary?.let {
            Badge.value(
                mode = settings.mode,
                summary = it,
                preferredProvider = settings.current.preferredProvider,
                preferredAccountId = settings.current.preferredAccountId,
            )
        }

        val lines = detailLines(summary)

        provideContent {
            GlanceTheme {
                Column(
                    modifier = GlanceModifier
                        .fillMaxSize()
                        .padding(12.dp)
                        .clickable(actionStartActivity<MainActivity>()),
                ) {
                    Row(modifier = GlanceModifier.fillMaxWidth()) {
                        Image(
                            provider = ImageProvider(R.drawable.ic_stat_quota),
                            contentDescription = null,
                            colorFilter = ColorFilter.tint(inkColor(state, summary)),
                        )
                        Spacer(modifier = GlanceModifier.width(6.dp))
                        Text(
                            text = badge ?: statusWord(state),
                            style = TextStyle(
                                fontSize = 18.sp,
                                fontWeight = FontWeight.Bold,
                                color = inkColor(state, summary),
                            ),
                        )
                    }
                    for (line in lines) {
                        Text(
                            text = line,
                            style = TextStyle(
                                fontSize = 11.sp,
                                color = ColorProvider(Color(0xFF64748B)),
                            ),
                        )
                    }
                }
            }
        }
    }

    private fun statusWord(state: RenderState): String = when (state) {
        RenderState.NotConfigured -> "set up llm-stats"
        is RenderState.Reauth -> "re-auth required"
        is RenderState.Unreachable -> "offline"
        else -> "llm-stats"
    }

    private fun detailLines(summary: Summary?): List<String> {
        if (summary == null) return emptyList()
        val ordered = summary.accounts.sortedWith(
            compareByDescending<AccountSummary> { it.isWarning }.thenBy { it.sortOrder },
        )
        val lines = ordered.take(MAX_DETAIL_LINES).map { account ->
            val snapshot = account.latest
            val value = snapshot?.remaining?.let { Format.value(it, snapshot.unit) } ?: "—"
            "${account.label}: $value"
        }
        return lines + "synced " + Format.relative(summary.generatedAt)
    }

    /**
     * Glance's ColorProvider wraps a Compose Color (or a resource id), not a
     * ColorStateList — and it is not night-aware, so the ink stays dark and the
     * launcher's own background contrast handling applies.
     */
    private fun inkColor(state: RenderState, summary: Summary?): ColorProvider {
        val color = when {
            state is RenderState.Reauth || state is RenderState.Unreachable -> Color(0xFFB45309)
            summary?.hasWarnings == true -> Color(0xFFB91C1C)
            else -> Color(0xFF0F172A)
        }
        return ColorProvider(color)
    }

    companion object {
        private const val MAX_DETAIL_LINES = 3

        /** Repaints every placed instance. Safe to call when none exist. */
        suspend fun pushAll(context: Context) {
            val widget = QuotaWidget()
            val manager = GlanceAppWidgetManager(context)
            manager.getGlanceIds(QuotaWidget::class.java).forEach { id ->
                widget.update(context, id)
            }
        }

        /** Fire-and-forget variant for callers outside a coroutine. */
        fun refresh(context: Context) {
            CoroutineScope(Dispatchers.Default).launch { pushAll(context) }
        }
    }
}

/** Receiver declared in the manifest; Glance supplies the lifecycle. */
class QuotaWidgetReceiver : GlanceAppWidgetReceiver() {
    override val glanceAppWidget: GlanceAppWidget = QuotaWidget()
}
