package com.llmstats.android.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable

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
    MaterialTheme(
        colorScheme = DashboardColors.scheme(darkTheme),
        content = content,
    )
}
