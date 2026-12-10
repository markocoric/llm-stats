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

private enum class Screen { Status, Settings, Setup }

/**
 * One [Scaffold] owns the whole app.
 *
 * Earlier, Settings and Setup were rendered as bare `Column`s outside the
 * Scaffold. With edge-to-edge enabled that meant no status-bar or navigation-bar
 * insets and no TopAppBar: the first row sat under the status bar and the bottom
 * of the list under the gesture bar. Every screen now receives Scaffold's
 * `contentPadding`, and settings uses the platform back affordance (arrow +
 * [BackHandler]) instead of a button at the bottom of the list.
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
    var screen by remember {
        mutableStateOf(
            if (settings.current.serverUrl.isBlank()) Screen.Setup else Screen.Status,
        )
    }

    BackHandler(enabled = screen == Screen.Settings) { screen = Screen.Status }

    Scaffold(
        topBar = {
            when (screen) {
                Screen.Status -> TopAppBar(
                    title = { Text("llm-stats") },
                    actions = {
                        IconButton(onClick = { screen = Screen.Settings }) {
                            Icon(Icons.Filled.Settings, contentDescription = "Settings")
                        }
                    },
                )

                Screen.Settings -> TopAppBar(
                    title = { Text("Settings") },
                    navigationIcon = {
                        IconButton(onClick = { screen = Screen.Status }) {
                            Icon(
                                Icons.AutoMirrored.Filled.ArrowBack,
                                contentDescription = "Back",
                            )
                        }
                    },
                )

                Screen.Setup -> TopAppBar(title = { Text("Connect to your server") })
            }
        },
    ) { padding ->
        when (screen) {
            Screen.Setup -> SetupScreen(
                modifier = Modifier.padding(padding),
                settings = settings,
                tokenStore = tokenStore,
                onDone = { screen = Screen.Status },
            )

            Screen.Settings -> SettingsScreen(
                modifier = Modifier.padding(padding),
                repository = repository,
                settings = settings,
                onReconfigure = { screen = Screen.Setup },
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
                    OutlinedButton(onClick = { screen = Screen.Settings }) { Text("Settings") }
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
