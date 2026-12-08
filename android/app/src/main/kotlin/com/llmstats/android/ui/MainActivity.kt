package com.llmstats.android.ui

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import com.llmstats.android.container
import com.llmstats.android.sync.SyncScheduler
import com.llmstats.android.theme.LlmStatsTheme
import com.llmstats.android.ui.settings.SettingsScreen
import com.llmstats.android.ui.status.StatusScreen

class MainActivity : ComponentActivity() {

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()

        // Opening the app is an explicit user gesture: sync right away rather than
        // waiting for the next periodic window.
        SyncScheduler.syncNow(applicationContext)

        val focusAccountId = intent?.getStringExtra(EXTRA_ACCOUNT_ID)

        setContent {
            LlmStatsTheme {
                AppRoot(
                    repository = applicationContext.container.repository,
                    settings = applicationContext.container.settings,
                    tokenStore = applicationContext.container.tokenStore,
                    initialFocusAccountId = focusAccountId,
                    onRefresh = { SyncScheduler.syncNow(applicationContext) },
                )
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
    }

    companion object {
        const val EXTRA_ACCOUNT_ID = "com.llmstats.android.extra.ACCOUNT_ID"
    }
}
