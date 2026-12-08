package com.llmstats.android

import android.app.Application
import androidx.work.Configuration
import com.llmstats.android.notify.Channels
import com.llmstats.android.sync.SyncScheduler

/**
 * Owns the dependency graph and schedules background work.
 *
 * WorkManager is initialized on demand ([Configuration.Provider]) rather than by
 * the default initializer so the container exists before any worker runs; the
 * manifest removes `WorkManagerInitializer` accordingly.
 */
class LlmStatsApp : Application(), Configuration.Provider {

    lateinit var container: AppContainer
        private set

    override fun onCreate() {
        super.onCreate()
        container = AppContainer(this)

        // Channels must exist before the first notification is posted, and their
        // ids are permanent — never reuse an id with different settings.
        Channels.create(this)

        SyncScheduler.ensurePeriodic(this)
    }

    override val workManagerConfiguration: Configuration
        get() = Configuration.Builder()
            // Sync work is low priority; the server is the only writer of real
            // data, so a delayed run is harmless.
            .setMinimumLoggingLevel(android.util.Log.INFO)
            .build()
}
