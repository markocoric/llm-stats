package com.llmstats.android.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import com.llmstats.android.domain.ProviderCatalog

/**
 * Colours copied verbatim from `server/web/assets/styles.css`, so the Android
 * status screen and the web dashboard read as the same product.
 *
 * Dynamic (Monet) colour was deliberately dropped: on HyperOS it produced a
 * near-black `primary` and flat grey `surface`, which made every card look
 * identical and hid the per-provider accents entirely.
 */
object DashboardColors {

    // Dark (:root)
    private val DarkBackground = Color(0xFF080D1A)
    private val DarkBackgroundSoft = Color(0xFF0D1426)
    private val DarkCard = Color(0xFF111A2F)
    private val DarkBorder = Color(0xFF223052)
    private val DarkText = Color(0xFFE9EEFC)
    private val DarkTextMuted = Color(0xFF94A3B8)
    private val DarkAccent = Color(0xFF6366F1)
    private val DarkWarn = Color(0xFFF59E0B)
    private val DarkDanger = Color(0xFFEF4444)

    // Light (@media prefers-color-scheme: light)
    private val LightBackground = Color(0xFFF2F5FB)
    private val LightBackgroundSoft = Color(0xFFE9EEF8)
    private val LightCard = Color(0xFFFFFFFF)
    private val LightBorder = Color(0xFFDBE3F2)
    private val LightText = Color(0xFF0E1729)
    private val LightTextMuted = Color(0xFF5B6B86)
    private val LightAccent = Color(0xFF4F46E5)
    private val LightWarn = Color(0xFFB45309)
    private val LightDanger = Color(0xFFB91C1C)

    fun scheme(darkTheme: Boolean): ColorScheme = if (darkTheme) {
        darkColorScheme(
            primary = DarkAccent,
            background = DarkBackground,
            surface = DarkCard,
            surfaceVariant = DarkBackgroundSoft,
            outline = DarkBorder,
            onSurface = DarkText,
            onSurfaceVariant = DarkTextMuted,
            onPrimary = Color.White,
            error = DarkDanger,
            onError = Color.White,
        )
    } else {
        lightColorScheme(
            primary = LightAccent,
            background = LightBackground,
            surface = LightCard,
            surfaceVariant = LightBackgroundSoft,
            outline = LightBorder,
            onSurface = LightText,
            onSurfaceVariant = LightTextMuted,
            onPrimary = Color.White,
            error = LightDanger,
            onError = Color.White,
        )
    }

    fun warnColor(darkTheme: Boolean): Color = if (darkTheme) DarkWarn else LightWarn

    fun cardColor(darkTheme: Boolean): Color = if (darkTheme) DarkCard else LightCard

    fun trackColor(darkTheme: Boolean): Color =
        if (darkTheme) DarkBackgroundSoft else LightBackgroundSoft

    /** Same hex values as `PROVIDERS[].accent` in the dashboard. */
    fun providerColor(provider: String): Color = Color(ProviderCatalog.accent(provider))

    /**
     * Chart tooltip surface: `rgba(8, 13, 26, 0.94)` in `app.js`. Deliberately
     * theme-independent, exactly like the web tooltip, which stays dark in both
     * colour schemes.
     */
    fun tooltipColor(): Color = DarkBackground.copy(alpha = 0.94f)

    /** Muted text on [tooltipColor], for the tooltip's date line. */
    fun tooltipTextColor(): Color = DarkTextMuted

    /** A 6% warning tint over the card, matching CSS `color-mix(warn 6%, card)`. */
    fun warningCardColor(darkTheme: Boolean): Color =
        lerp(cardColor(darkTheme), warnColor(darkTheme), 0.06f)
}

/** Convenience accessor for composables. */
@Composable
fun dashboardWarnColor(): Color = DashboardColors.warnColor(isSystemInDarkTheme())
