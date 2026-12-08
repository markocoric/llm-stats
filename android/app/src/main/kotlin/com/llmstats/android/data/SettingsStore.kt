package com.llmstats.android.data

import com.llmstats.android.domain.BadgeMode
import java.io.File
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json

/**
 * User preferences, persisted as plain JSON in app-private storage.
 *
 * Deliberately not `DataStore`: the settings are a handful of primitives that are
 * always read as a group, and one immutable file keeps the worker, the widget and
 * the tile reading the same snapshot without coordinating three streams.
 *
 * The server token is *not* stored here — see [TokenStore].
 */
class SettingsStore(
    private val file: File,
    private val json: Json = Json { ignoreUnknownKeys = true; prettyPrint = true },
) {

    @Serializable
    data class Settings(
        val serverUrl: String = "",
        val badgeMode: String = BadgeMode.TOTAL.storageKey,
        val preferredProvider: String = "",
        val preferredAccountId: String = "",
        val intervalMinutes: Int = DEFAULT_INTERVAL_MINUTES,
        val alertsEnabled: Boolean = true,
        val repinAfterDismissal: Boolean = false,
        /**
         * Interval the periodic worker was last scheduled with. Compared against
         * [intervalMinutes] so a schedule is only replaced when it actually
         * changed — replacing it resets the timer and would push each next run
         * forward on every app launch.
         */
        val appliedIntervalMinutes: Int = 0,
        /**
         * When the user last swiped the badge away. Not used to decide whether to
         * repost (that is [repinAfterDismissal]); it exists so Settings can offer
         * "show the badge again" and so the timestamp survives a reboot.
         */
        val lastDismissedAtEpochSecond: Long = 0,
    )

    val mode: BadgeMode get() = BadgeMode.fromStorageKey(current.badgeMode)

    private val mutable = MutableStateFlow(load())
    val state: StateFlow<Settings> = mutable.asStateFlow()

    var current: Settings = mutable.value
        private set

    private fun load(): Settings = try {
        if (file.isFile) json.decodeFromString(Settings.serializer(), file.readText())
        else Settings()
    } catch (_: Exception) {
        // A corrupt settings file must not brick the app; fall back to defaults
        // and let the next write repair it.
        Settings()
    }

    fun update(transform: (Settings) -> Settings) {
        val next = transform(current)
        current = next
        mutable.value = next
        runCatching {
            file.parentFile?.mkdirs()
            file.writeText(json.encodeToString(Settings.serializer(), next))
        }
    }

    /** Interval the scheduler applies, clamped to what WorkManager accepts. */
    val intervalMinutes: Int
        get() = current.intervalMinutes.coerceIn(MIN_INTERVAL_MINUTES, MAX_INTERVAL_MINUTES)

    companion object {
        /** WorkManager's periodic floor; anything below is silently raised. */
        const val MIN_INTERVAL_MINUTES = 15
        const val MAX_INTERVAL_MINUTES = 24 * 60
        const val DEFAULT_INTERVAL_MINUTES = 15

        val allowedIntervals: List<Int> = listOf(15, 30, 60)
    }
}
