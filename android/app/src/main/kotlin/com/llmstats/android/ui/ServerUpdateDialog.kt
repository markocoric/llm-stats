package com.llmstats.android.ui

import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import com.llmstats.android.data.REQUIRED_SERVER_VERSION

/** Blocks the app when the configured server is older than this client requires. */
@Composable
fun ServerUpdateDialog(
    serverVersion: String?,
    onDismiss: () -> Unit,
) {
    val running = serverVersion?.takeIf { it.isNotBlank() } ?: "unknown"
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Server update required") },
        text = {
            Text(
                "Your server is running version $running, but this app requires " +
                    "version $REQUIRED_SERVER_VERSION or higher.\n\n" +
                    "Please update your server and try again.",
            )
        },
        confirmButton = {
            TextButton(onClick = onDismiss) { Text("OK") }
        },
    )
}
