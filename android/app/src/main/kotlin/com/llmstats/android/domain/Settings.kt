package com.llmstats.android.domain

import kotlinx.serialization.Serializable

/**
 * Which colour scheme the app should render.
 *
 * Persisted in [com.llmstats.android.data.SettingsStore] as an enum name so a
 * value written by an older build (or a hand-edited file) can never crash the
 * screen: an unknown entry fails decoding and the store falls back to defaults.
 */
@Serializable
enum class ThemeMode {
    /** Follow the Android system dark theme setting. */
    SYSTEM,

    /** Always use the light palette. */
    LIGHT,

    /** Always use the dark palette. */
    DARK,
}
