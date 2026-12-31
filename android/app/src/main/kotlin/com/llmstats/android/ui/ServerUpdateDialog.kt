package com.llmstats.android.ui

import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import com.llmstats.android.R
import com.llmstats.android.data.REQUIRED_SERVER_VERSION

/** Blocks the app when the configured server is older than this client requires. */
@Composable
fun ServerUpdateDialog(
    serverVersion: String?,
    onDismiss: () -> Unit,
) {
    val running = serverVersion?.takeIf { it.isNotBlank() } ?: stringResource(R.string.unknown)
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.server_update_title)) },
        text = {
            Text(
                stringResource(
                    R.string.server_update_body,
                    running,
                    REQUIRED_SERVER_VERSION,
                ),
            )
        },
        confirmButton = {
            TextButton(onClick = onDismiss) { Text(stringResource(R.string.ok)) }
        },
    )
}
