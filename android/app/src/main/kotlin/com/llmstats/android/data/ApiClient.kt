package com.llmstats.android.data

import com.llmstats.android.domain.Summary
import java.io.IOException
import java.util.concurrent.TimeUnit
import kotlinx.serialization.json.Json
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.Response

/**
 * Minimal client for the parts of `/api/v1` this app needs: read the summary,
 * nudge a refresh, check health.
 *
 * Authentication is the static bearer token, identical to the macOS app. Account
 * writes are intentionally not implemented: the phone is a viewer, so a lost
 * device cannot be used to add or delete accounts *from this binary*, and keeping
 * the surface small is worth more than convenience here.
 *
 * Calls block by design. Every caller is a `CoroutineWorker` or a
 * `Dispatchers.IO` coroutine, which is already off the main thread; adding an
 * async layer would only duplicate OkHttp's own dispatching.
 *
 * `open` so the cache tests can substitute a fake without a socket; the class has
 * no other subclasses.
 */
open class ApiClient(
    private val baseUrl: String,
    private val token: String,
    private val client: OkHttpClient = DEFAULT,
    private val json: Json = JSON,
) {

    /** Outcome of a request, classified so callers can decide about the cache. */
    sealed interface Outcome {
        data class Success(val summary: Summary) : Outcome

        /** Credentials rejected: keep the cache, ask the user for a new token. */
        data object Unauthorized : Outcome

        /** Throttled by the server; not an error the user can act on. */
        data object Throttled : Outcome

        /** Network/TLS/timeout: keep showing the last known values. */
        data class Unreachable(val reason: String) : Outcome

        /** Server answered but the payload is unusable, or an unexpected HTTP code. */
        data class Invalid(val detail: String) : Outcome
    }

    open fun summary(): Outcome {
        val url = apiUrl("/summary") ?: return Outcome.Invalid("server URL is not configured")
        val request = Request.Builder()
            .url(url)
            .get()
            .header(AUTHORIZATION, "Bearer $token")
            .header("accept", "application/json")
            .build()

        return call(request) { response ->
            val body = response.body.string()
            Outcome.Success(json.decodeFromString(Summary.serializer(), body))
        }
    }

    /**
     * Asks the server to poll providers now. The endpoint throttles repeats
     * (15 s), so a 429 is surfaced instead of retried.
     */
    fun refreshAll(): Outcome {
        val url = apiUrl("/refresh") ?: return Outcome.Invalid("server URL is not configured")
        val request = Request.Builder()
            .url(url)
            .post(EMPTY_BODY)
            .header(AUTHORIZATION, "Bearer $token")
            .header("accept", "application/json")
            .build()

        // The response is a summary; the caller re-reads it anyway, so the body
        // is only parsed to confirm the envelope still matches.
        return call(request) { response ->
            Outcome.Success(json.decodeFromString(Summary.serializer(), response.body.string()))
        }
    }

    private fun call(request: Request, decode: (Response) -> Outcome): Outcome {
        if (token.isBlank()) return Outcome.Invalid("no access token configured")

        return try {
            client.newCall(request).execute().use { response ->
                when {
                    response.code == 401 || response.code == 403 -> Outcome.Unauthorized
                    response.code == 429 -> Outcome.Throttled
                    !response.isSuccessful ->
                        Outcome.Invalid("server returned HTTP ${response.code}")
                    else -> decode(response)
                }
            }
        } catch (error: IOException) {
            Outcome.Unreachable(error.message?.take(160) ?: error.javaClass.simpleName)
        } catch (error: Exception) {
            // A schema change must be loud in the UI but must never crash the
            // sync loop: an unhandled throw here would kill the worker process.
            Outcome.Invalid("unexpected payload: ${error.message?.take(160) ?: "parse error"}")
        }
    }

    /**
     * Turns a user-entered host or URL into an `/api/v1/<path>` endpoint.
     *
     * Accepting a bare host (`stats.example.com`) is deliberate: it is what a
     * person types. Cleartext is blocked by the network security config rather
     * than by string checks here, so this function never has to guess policy.
     */
    internal fun apiUrl(path: String): String? {
        val base = baseUrl.trim().trimEnd('/')
        if (base.isEmpty()) return null
        val withScheme = if (BASE_HTTP.containsMatchIn(base)) base else "https://$base"
        // Tolerate a URL that already includes the API prefix.
        return if (withScheme.endsWith("/api/v1")) {
            withScheme + path
        } else {
            withScheme + "/api/v1" + path
        }
    }

    private companion object {
        const val AUTHORIZATION = "authorization"

        val JSON = Json {
            ignoreUnknownKeys = true
            coerceInputValues = true
        }

        val EMPTY_BODY = ByteArray(0).toRequestBody("application/json".toMediaType())

        val BASE_HTTP = Regex("^https?://", RegexOption.IGNORE_CASE)

        val DEFAULT = OkHttpClient.Builder()
            .connectTimeout(10, TimeUnit.SECONDS)
            .readTimeout(20, TimeUnit.SECONDS)
            .callTimeout(30, TimeUnit.SECONDS)
            .retryOnConnectionFailure(true)
            .build()
    }
}
