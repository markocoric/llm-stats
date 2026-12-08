package com.llmstats.android.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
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
 * Navigation is intentionally hand-rolled: two screens plus a setup gate. A
 * navigation library would add a dependency without adding behaviour at this size.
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
    var showSettings by remember { mutableStateOf(false) }
    var showSetup by remember { mutableStateOf(settings.current.serverUrl.isBlank()) }

    when {
        showSetup -> SetupScreen(
            settings = settings,
            tokenStore = tokenStore,
            onDone = { showSetup = false },
        )

        showSettings -> SettingsScreen(
            repository = repository,
            settings = settings,
            onBack = { showSettings = false },
            onReconfigure = {
                showSettings = false
                showSetup = true
            },
        )

        else -> Scaffold(
            topBar = {
                TopAppBar(
                    title = { Text("llm-stats") },
                    actions = {
                        IconButton(onClick = { showSettings = true }) {
                            Icon(Icons.Filled.Settings, contentDescription = "Settings")
                        }
                    },
                )
            },
        ) { padding ->
            Column(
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
                    OutlinedButton(onClick = { showSettings = true }) { Text("Settings") }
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
