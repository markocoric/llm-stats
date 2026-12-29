package com.llmstats.android.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.staticCompositionLocalOf

/**
 * The resolved dark/light decision for the current composition, i.e. the value
 * derived from the user's [com.llmstats.android.domain.ThemeMode] preference
 * rather than the OS setting. Provider-card and chart helpers read this so an
 * explicit Light/Dark override applies everywhere, not only to Material roles.
 */
val LocalDarkTheme = staticCompositionLocalOf { false }

/**
 * Fixed colour schemes matching `server/web/assets/styles.css`.
 *
 * Dynamic (Monet) colour was removed: on HyperOS it made `primary` almost black
 * and `surface` a flat grey, so every provider card looked the same and the
 * accents that the dashboard uses as the main visual signal disappeared.
 * Provider accents are fixed hex values shared by all three clients.
 */
@Composable
fun LlmStatsTheme(
    darkTheme: Boolean = isSystemInDarkTheme(),
    content: @Composable () -> Unit,
) {
    CompositionLocalProvider(LocalDarkTheme provides darkTheme) {
        MaterialTheme(
            colorScheme = DashboardColors.scheme(darkTheme),
            content = content,
        )
    }
}
