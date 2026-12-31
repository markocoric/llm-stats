package com.llmstats.android.ui.setup

import android.Manifest
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import androidx.core.app.NotificationManagerCompat
import com.llmstats.android.BuildConfig
import com.llmstats.android.R
import com.llmstats.android.data.ApiClient
import com.llmstats.android.data.SettingsStore
import com.llmstats.android.data.TokenStore
import com.llmstats.android.sync.SyncScheduler
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * First-run configuration: host, token, notification permission, badge mode.
 *
 * The same screen also serves "Change server" from Settings ([isReconfigure]). In
 * that case the token already in the Keystore-backed store is reused (still
 * masked), so changing the host does not mean retyping a secret the user cannot
 * see — and back returns to Settings rather than finishing the app.
 *
 * "Test connection" runs on the caller's IO dispatcher and reports the classified
 * outcome, so a wrong scheme, a wrong token and an unusable payload each get their
 * own message instead of one generic failure.
 */
@Composable
fun SetupScreen(
    modifier: Modifier = Modifier,
    settings: SettingsStore,
    tokenStore: TokenStore,
    isReconfigure: Boolean = false,
    onDone: () -> Unit,
) {
    val context = androidx.compose.ui.platform.LocalContext.current
    val resources = LocalResources.current
    var url by remember {
        mutableStateOf(
            settings.current.serverUrl.ifBlank { BuildConfig.DEFAULT_SERVER_URL },
        )
    }
    // read once when the screen enters the composition; load() never throws.
    var token by remember { mutableStateOf(tokenStore.load().orEmpty()) }
    var status by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()

    // Android 13+ drops the badge silently without this; the request is tied to
    // finishing setup, which is the moment it is explained.
    val permissionLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestPermission(),
    ) { granted ->
        status = if (granted) {
            resources.getString(R.string.setup_ready)
        } else {
            resources.getString(R.string.setup_notifications_off)
        }
    }

    Column(
        modifier = modifier
            .fillMaxWidth()
            .imePadding()
            .padding(24.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Text(stringResource(R.string.setup_title), style = MaterialTheme.typography.headlineSmall)
        Text(
            text = stringResource(R.string.setup_description),
            style = MaterialTheme.typography.bodySmall,
        )

        OutlinedTextField(
            value = url,
            onValueChange = { url = it },
            label = { Text(stringResource(R.string.setup_server_url)) },
            placeholder = { Text(stringResource(R.string.setup_server_url_placeholder)) },
            singleLine = true,
            modifier = Modifier.fillMaxWidth(),
        )

        OutlinedTextField(
            value = token,
            onValueChange = { token = it },
            label = { Text(stringResource(R.string.setup_token)) },
            singleLine = true,
            visualTransformation = PasswordVisualTransformation(),
            modifier = Modifier.fillMaxWidth(),
        )

        Button(
            enabled = !busy && url.isNotBlank() && token.isNotBlank(),
            onClick = {
                busy = true
                status = resources.getString(R.string.setup_testing)
                scope.launch {
                    val outcome = withContext(Dispatchers.IO) {
                        ApiClient(url, token).summary()
                    }
                    status = when (outcome) {
                        is ApiClient.Outcome.Success ->
                            resources.getString(R.string.setup_connected, outcome.summary.accounts.size)
                        ApiClient.Outcome.Unauthorized ->
                            resources.getString(R.string.setup_unauthorized)
                        ApiClient.Outcome.Throttled ->
                            resources.getString(R.string.setup_throttled)
                        is ApiClient.Outcome.Unreachable ->
                            resources.getString(R.string.setup_unreachable, outcome.reason)
                        is ApiClient.Outcome.Invalid ->
                            resources.getString(R.string.setup_invalid, outcome.detail)
                    }
                    busy = false
                }
            },
        ) { Text(stringResource(R.string.setup_test_connection)) }

        status?.let {
            Text(it, style = MaterialTheme.typography.bodySmall)
        }

        Button(
            enabled = url.isNotBlank() && token.isNotBlank(),
            onClick = {
                settings.update { it.copy(serverUrl = url.trim().trimEnd('/')) }
                // The token goes to the Keystore-backed store, never to settings.json.
                tokenStore.save(token)
                SyncScheduler.ensurePeriodic(context)
                SyncScheduler.syncNow(context)

                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
                    !NotificationManagerCompat.from(context).areNotificationsEnabled()
                ) {
                    permissionLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
                }
                onDone()
            },
        ) { Text(if (isReconfigure) stringResource(R.string.save) else stringResource(R.string.setup_save_and_finish)) }
    }
}
