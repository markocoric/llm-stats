package com.llmstats.android.ui.analytics

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.llmstats.android.R
import com.llmstats.android.data.AnalyticsLoader
import com.llmstats.android.domain.DeviceOllamaStatus
import com.llmstats.android.domain.LocalOllamaModelView
import com.llmstats.android.domain.LocalOllamaStatusResponse
import com.llmstats.android.theme.DashboardColors
import com.llmstats.android.theme.LocalDarkTheme

private val LocalCardShape = RoundedCornerShape(16.dp)

private sealed interface LocalViewState {
    data object Loading : LocalViewState
    data class Ready(val response: LocalOllamaStatusResponse) : LocalViewState
    data object Error : LocalViewState
}

/** Shows the latest local Ollama models reported by every device. */
@Composable
fun LocalOllamaTab(
    loader: AnalyticsLoader,
    modifier: Modifier = Modifier,
) {
    var viewState by remember { mutableStateOf<LocalViewState>(LocalViewState.Loading) }
    val requestSeq = remember { intArrayOf(0) }

    LaunchedEffect(loader) {
        requestSeq[0] += 1
        val seq = requestSeq[0]
        viewState = LocalViewState.Loading
        val response = loader.loadLocalOllama()
        if (seq == requestSeq[0]) {
            viewState = if (response == null) {
                LocalViewState.Error
            } else {
                LocalViewState.Ready(response)
            }
        }
    }

    when (val current = viewState) {
        LocalViewState.Loading -> Box(
            modifier = Modifier.fillMaxWidth().padding(vertical = 32.dp),
            contentAlignment = Alignment.Center,
        ) { CircularProgressIndicator() }

        LocalViewState.Error -> Text(
            text = stringResource(R.string.local_load_error),
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )

        is LocalViewState.Ready -> {
            val devices = current.response.devices
            if (devices.isEmpty()) {
                Text(
                    text = stringResource(R.string.local_empty),
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            } else {
                LazyColumn(
                    modifier = modifier.fillMaxWidth(),
                    contentPadding = PaddingValues(vertical = 4.dp),
                    verticalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    for (device in devices) {
                        item(key = "device-${device.deviceId}") {
                            DeviceCard(device)
                        }
                        items(
                            device.models,
                            key = { "${device.deviceId}-${it.modelName}" },
                        ) { model ->
                            LocalModelRow(model)
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun DeviceCard(device: DeviceOllamaStatus) {
    Card(
        modifier = Modifier.fillMaxWidth(),
        shape = LocalCardShape,
        colors = CardDefaults.cardColors(
            containerColor = DashboardColors.cardColor(LocalDarkTheme.current),
        ),
    ) {
        Column(modifier = Modifier.padding(14.dp)) {
            Text(
                text = device.deviceId.ifBlank { stringResource(R.string.local_device) },
                style = MaterialTheme.typography.titleSmall,
                fontWeight = FontWeight.SemiBold,
            )
            Spacer(modifier = Modifier.height(2.dp))
            Text(
                text = stringResource(R.string.local_models_report, device.models.size, device.recordedAt),
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

@Composable
private fun LocalModelRow(model: LocalOllamaModelView) {
    Card(
        modifier = Modifier.fillMaxWidth(),
        shape = LocalCardShape,
        colors = CardDefaults.cardColors(
            containerColor = DashboardColors.cardColor(LocalDarkTheme.current),
        ),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth().padding(12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = model.modelName,
                style = MaterialTheme.typography.bodyMedium,
                modifier = Modifier.weight(1f),
            )
            val size = model.sizeBytes?.let(::formatBytes)
            if (size != null) {
                Text(
                    text = size,
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
    }
}

private fun formatBytes(bytes: Long): String {
    if (bytes < 0) return "—"
    val kb = 1024.0
    val mb = kb * 1024.0
    val gb = mb * 1024.0
    return when {
        bytes >= gb -> String.format("%.1f GB", bytes / gb)
        bytes >= mb -> String.format("%.1f MB", bytes / mb)
        bytes >= kb -> String.format("%.1f KB", bytes / kb)
        else -> "$bytes B"
    }
}
