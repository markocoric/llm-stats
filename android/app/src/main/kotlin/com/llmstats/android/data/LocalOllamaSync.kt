package com.llmstats.android.data

import com.llmstats.android.domain.LocalOllamaModelView
import com.llmstats.android.domain.LocalOllamaReportRequest
import java.io.IOException
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import okhttp3.OkHttpClient
import okhttp3.Request

/**
 * Polls a local Ollama instance on the LAN and forwards the model list to our
 * self-hosted server.
 *
 * The server lives in the cloud and cannot reach the phone's LAN, so the
 * Android client is the bridge: `GET /api/tags` locally, then
 * `POST /api/v1/local-ollama/report` to the server. The local request carries
 * no provider secret; the server request uses the normal bearer token via
 * [ApiClient].
 */
class LocalOllamaSync(
    private val settings: SettingsStore,
    private val tokens: TokenProvider,
    private val deviceId: String,
    private val clientFactory: (url: String, token: String) -> ApiClient = ::ApiClient,
    private val localClient: OkHttpClient = DEFAULT_LOCAL_CLIENT,
    private val json: Json = JSON,
) {

    sealed interface Outcome {
        data class Success(val models: List<LocalOllamaModelView>) : Outcome
        data class LocalFailure(val reason: String) : Outcome
        data class ServerFailure(val reason: String) : Outcome
    }

    suspend fun sync(address: String): Outcome = withContext(Dispatchers.IO) {
        val base = normalizeAddress(address)
        if (base == null) {
            return@withContext Outcome.LocalFailure("Local Ollama address is empty")
        }

        val models = try {
            fetchModels(base)
        } catch (error: IOException) {
            return@withContext Outcome.LocalFailure(
                error.message?.take(160) ?: "Could not reach local Ollama",
            )
        } catch (error: Exception) {
            return@withContext Outcome.LocalFailure(
                "Invalid response from local Ollama: ${error.message?.take(160) ?: "parse error"}",
            )
        }

        val server = clientFactory(settings.current.serverUrl, tokens.load().orEmpty())
        val reported = server.reportLocalOllama(
            LocalOllamaReportRequest(
                deviceId = deviceId,
                models = models,
                status = "ok",
            ),
        )
        if (reported) {
            Outcome.Success(models)
        } else {
            Outcome.ServerFailure("Could not report to the LLM Stats server")
        }
    }

    private fun fetchModels(base: String): List<LocalOllamaModelView> {
        val request = Request.Builder()
            .url("$base/api/tags")
            .header("accept", "application/json")
            .get()
            .build()
        localClient.newCall(request).execute().use { response ->
            if (!response.isSuccessful) {
                throw IOException("Local Ollama returned HTTP ${response.code}")
            }
            val payload = json.decodeFromString(
                OllamaTagsResponse.serializer(),
                response.body.string(),
            )
            return payload.models.mapNotNull { model ->
                val name = model.name.ifBlank { model.model }.trim()
                if (name.isEmpty()) return@mapNotNull null
                LocalOllamaModelView(
                    modelName = name,
                    sizeBytes = model.size?.takeIf { it >= 0 },
                    vramUsageBytes = null,
                )
            }
        }
    }

    companion object {
        private val JSON = Json {
            ignoreUnknownKeys = true
            coerceInputValues = true
        }

        private val DEFAULT_LOCAL_CLIENT = OkHttpClient.Builder()
            .connectTimeout(4, TimeUnit.SECONDS)
            .readTimeout(10, TimeUnit.SECONDS)
            .callTimeout(15, TimeUnit.SECONDS)
            .retryOnConnectionFailure(false)
            .build()

        /**
         * Accepts `192.168.1.50:11434` as well as a full URL and always talks
         * HTTP to the local instance (HTTPS is rare on a home LAN and the
         * manifest permits cleartext for this flow).
         *
         * Defense in depth: cleartext targets must be local hosts. The release
         * manifest permits cleartext process-wide, so this guard keeps the
         * token-less LAN poller from ever being aimed at a public HTTP
         * endpoint, and any future misuse fails loudly instead of silently.
         */
        internal fun normalizeAddress(raw: String): String? {
            val trimmed = raw.trim().trimEnd('/')
            if (trimmed.isEmpty()) return null
            val withScheme = if (trimmed.startsWith("http://", ignoreCase = true) ||
                trimmed.startsWith("https://", ignoreCase = true)
            ) {
                trimmed
            } else {
                "http://$trimmed"
            }
            val host = runCatching { java.net.URI(withScheme).host }.getOrNull() ?: return null
            val isCleartext = withScheme.startsWith("http://", ignoreCase = true)
            if (isCleartext && !isLocalHost(host)) {
                return null
            }
            return withScheme
        }
    }
}

@Serializable
private data class OllamaTagsResponse(
    val models: List<OllamaTagModel> = emptyList(),
)

@Serializable
private data class OllamaTagModel(
    val name: String = "",
    val model: String = "",
    val size: Long? = null,
)
