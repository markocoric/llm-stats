package com.llmstats.android

import android.content.Context
import android.os.BatteryManager
import com.llmstats.android.data.SettingsStore
import com.llmstats.android.data.SummaryRepository
import com.llmstats.android.data.TokenStore
import com.llmstats.android.notify.AlertLog
import java.io.File

/**
 * Hand-wired dependencies.
 *
 * No Hilt: there are four objects to construct and the graph never changes at
 * runtime, so a generated DI layer would add build time and ProGuard surface for
 * nothing — matching the macOS app, which also has no container.
 */
class AppContainer(context: Context) {

    val settings: SettingsStore by lazy {
        SettingsStore(File(context.filesDir, "settings.json"))
    }

    val tokenStore: TokenStore by lazy { TokenStore(context) }

    val batteryManager: BatteryManager by lazy {
        context.getSystemService(Context.BATTERY_SERVICE) as BatteryManager
    }

    val alertLog: AlertLog by lazy { AlertLog(File(context.filesDir, "alert-log.txt")) }

    val repository: SummaryRepository by lazy {
        SummaryRepository(
            cacheFile = File(context.filesDir, "summary-cache.json"),
            settings = settings,
            tokens = tokenStore,
        )
    }
}

/** Access to the container from anywhere that holds a [Context]. */
val Context.container: AppContainer
    get() = (applicationContext as LlmStatsApp).container
