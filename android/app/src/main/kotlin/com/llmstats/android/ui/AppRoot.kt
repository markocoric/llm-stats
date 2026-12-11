package com.llmstats.android.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.llmstats.android.data.SettingsStore
import com.llmstats.android.data.SummaryRepository
import com.llmstats.android.data.TokenStore
import com.llmstats.android.ui.settings.SettingsScreen
import com.llmstats.android.ui.setup.SetupScreen
import com.llmstats.android.ui.status.StatusScreen

/**
 * One [Scaffold] owns the whole app.
 *
 * Earlier, Settings and Setup were rendered as bare `Column`s outside the
 * Scaffold. With edge-to-edge enabled that meant no status-bar or navigation-bar
 * insets and no TopAppBar: the first row sat under the status bar and the bottom
 * of the list under the gesture bar. Every screen now receives Scaffold's
 * `contentPadding`.
 *
 * Navigation is an explicit [AppBackStack] rather than a single screen value:
 * "Change server" opens Setup on top of Settings, so the platform back
 * affordance (arrow + [BackHandler]) must return to Settings instead of
 * finishing the Activity. Setup reached on first run has nothing behind it and
 * deliberately keeps no back arrow.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AppRoot(
    repository: SummaryRepository,
    settings: SettingsStore,
    tokenStore: TokenStore,
    initialFocusAccountId: String?,
    onRefresh: () -> Unit,
) {
    val state by repository.state.collectAsState()
    var backStack by remember {
        mutableStateOf(AppBackStack.initial(settings.current.serverUrl.isNotBlank()))
    }
    val screen = backStack.current

    fun goBack() {
        backStack.pop()?.let { backStack = it }
    }

    BackHandler(enabled = backStack.canGoBack) { goBack() }

    val backIcon: @Composable () -> Unit = {
        IconButton(onClick = { goBack() }) {
            Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "Back")
        }
    }

    Scaffold(
        topBar = {
            when (screen) {
                Screen.Status -> TopAppBar(
                    title = { Text("llm-stats") },
                    actions = {
                        IconButton(onClick = { backStack = backStack.push(Screen.Settings) }) {
                            Icon(Icons.Filled.Settings, contentDescription = "Settings")
                        }
                    },
                )

                Screen.Settings -> TopAppBar(
                    title = { Text("Settings") },
                    navigationIcon = backIcon,
                )

                Screen.Setup -> TopAppBar(
                    title = { Text("Connect to your server") },
                    // First-run setup has nothing to return to; reconfigure does.
                    navigationIcon = { if (backStack.canGoBack) backIcon() },
                )
            }
        },
    ) { padding ->
        when (screen) {
            Screen.Setup -> SetupScreen(
                modifier = Modifier.padding(padding),
                settings = settings,
                tokenStore = tokenStore,
                isReconfigure = backStack.canGoBack,
                onDone = {
                    backStack = backStack.pop() ?: backStack.root(Screen.Status)
                },
            )

            Screen.Settings -> SettingsScreen(
                modifier = Modifier.padding(padding),
                repository = repository,
                settings = settings,
                onReconfigure = { backStack = backStack.push(Screen.Setup) },
            )

            Screen.Status -> Column(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(padding)
                    .padding(horizontal = 16.dp),
            ) {
                StatusScreen(
                    state = state,
                    settings = settings,
                    focusAccountId = initialFocusAccountId,
                )

                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(vertical = 12.dp),
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Button(onClick = onRefresh) { Text("Refresh now") }
                    OutlinedButton(
                        onClick = { backStack = backStack.push(Screen.Settings) },
                    ) { Text("Settings") }
                }

                Text(
                    text = "Provider keys stay on the server; this app only reads it.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(bottom = 24.dp),
                )
            }
        }
    }
}
