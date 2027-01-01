package com.llmstats.android.data

import com.llmstats.android.domain.AnalyticsResponse
import com.llmstats.android.domain.CostIntelligenceResponse
import com.llmstats.android.domain.PlanRecommendationResponse
import com.llmstats.android.domain.Budget
import com.llmstats.android.domain.HistoryResponse
import com.llmstats.android.domain.LocalOllamaReportRequest
import com.llmstats.android.domain.LocalOllamaStatusResponse
import com.llmstats.android.domain.PricingHistoryPoint
import com.llmstats.android.domain.Summary
import java.io.IOException
import java.net.URLEncoder
import java.util.concurrent.TimeUnit
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.Json
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody

/**
 * Minimal client for the parts of `/api/v1` this app needs: read the summary,
 * nudge a refresh, and read one account's balance history.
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

    /** Outcome of a summary request, classified so callers can decide about the cache. */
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

    /**
     * Outcome of a history request. There is no cache for history, so only the
     * payload and a user-facing failure reason matter; the same HTTP/IO
     * classification as [Outcome] is reused (see [call]).
     */
    sealed interface HistoryOutcome {
        data class Success(val history: HistoryResponse) : HistoryOutcome
        data object Unauthorized : HistoryOutcome
        data object Throttled : HistoryOutcome
        data class Unreachable(val reason: String) : HistoryOutcome
        data class Invalid(val detail: String) : HistoryOutcome
    }

    open fun summary(
        badgeMode: String = "",
        preferredProvider: String = "",
        preferredAccountId: String = "",
    ): Outcome {
        val query = summaryQuery(badgeMode, preferredProvider, preferredAccountId)
        val url = apiUrl("/summary$query") ?: return Outcome.Invalid("server URL is not configured")
        val request = authorized(url).get().build()
        return when (val raw = call(request) { json.decodeFromString(Summary.serializer(), it) }) {
            is Raw.Success -> Outcome.Success(raw.value)
            Raw.Unauthorized -> Outcome.Unauthorized
            Raw.Throttled -> Outcome.Throttled
            is Raw.Invalid -> Outcome.Invalid(raw.detail)
            is Raw.Unreachable -> Outcome.Unreachable(raw.reason)
        }
    }

    /**
     * Asks the server to poll providers now. The endpoint throttles repeats
     * (15 s), so a 429 is surfaced instead of retried.
     */
    fun refreshAll(): Outcome {
        val url = apiUrl("/refresh") ?: return Outcome.Invalid("server URL is not configured")
        // The response is a summary; the caller re-reads it anyway, so the body
        // is only parsed to confirm the envelope still matches.
        val request = authorized(url).post(EMPTY_BODY).build()
        return when (val raw = call(request) { json.decodeFromString(Summary.serializer(), it) }) {
            is Raw.Success -> Outcome.Success(raw.value)
            Raw.Unauthorized -> Outcome.Unauthorized
            Raw.Throttled -> Outcome.Throttled
            is Raw.Invalid -> Outcome.Invalid(raw.detail)
            is Raw.Unreachable -> Outcome.Unreachable(raw.reason)
        }
    }

    /**
     * Reads the balance history for one account.
     *
     * `range` is one of the server's `24h|7d|30d` values; callers pass a fixed
     * [com.llmstats.android.domain.HistoryRange], so no 400 is possible here.
     * Account ids are the server's own UUIDs, but they are still encoded as a
     * single path segment: a value that ever stopped being a UUID must not be
     * able to escape the `/accounts/<id>/` path.
     */
    open fun history(accountId: String, range: String): HistoryOutcome {
        val id = URLEncoder.encode(accountId, Charsets.UTF_8.name())
            // URLEncoder speaks form encoding, where a space becomes "+". In a
            // path segment "+" is literal, so restore the percent form.
            .replace("+", "%20")
        val path = "/accounts/$id/history?range=$range"
        val url = apiUrl(path) ?: return HistoryOutcome.Invalid("server URL is not configured")
        val request = authorized(url).get().build()
        return when (
            val raw = call(request) { json.decodeFromString(HistoryResponse.serializer(), it) }
        ) {
            is Raw.Success -> HistoryOutcome.Success(raw.value)
            Raw.Unauthorized -> HistoryOutcome.Unauthorized
            Raw.Throttled -> HistoryOutcome.Throttled
            is Raw.Invalid -> HistoryOutcome.Invalid(raw.detail)
            is Raw.Unreachable -> HistoryOutcome.Unreachable(raw.reason)
        }
    }

    /**
     * Reads server-side analytics for one of `24h|7d|30d|90d`.
     *
     * The screen treats analytics as a best-effort panel: any transport or
     * payload failure returns `null` so the UI can show a retryable empty state
     * instead of crashing the composition.
     */
    open fun analytics(range: String, tag: String = ""): AnalyticsResponse? {
        val query = buildString {
            append("range=${encode(range)}")
            if (tag.isNotBlank()) append("&tag=${encode(tag)}")
        }
        val url = apiUrl("/analytics?$query") ?: return null
        if (token.isBlank()) return null
        val request = authorized(url).get().build()
        return try {
            client.newCall(request).execute().use { response ->
                if (response.isSuccessful) {
                    json.decodeFromString(
                        AnalyticsResponse.serializer(),
                        response.body.string(),
                    )
                } else {
                    null
                }
            }
        } catch (_: IOException) {
            null
        } catch (_: Exception) {
            null
        }
    }

    /**
     * Reads the server's 30-day provider cost intelligence comparison.
     *
     * Best-effort like [analytics]: any transport or payload failure returns
     * `null` so the screen can show an empty state instead of crashing.
     */
    open fun costIntelligence(): CostIntelligenceResponse? {
        val url = apiUrl("/cost-intelligence") ?: return null
        if (token.isBlank()) return null
        val request = authorized(url).get().build()
        return try {
            client.newCall(request).execute().use { response ->
                if (response.isSuccessful) {
                    json.decodeFromString(
                        CostIntelligenceResponse.serializer(),
                        response.body.string(),
                    )
                } else {
                    null
                }
            }
        } catch (_: IOException) {
            null
        } catch (_: Exception) {
            null
        }
    }

    /**
     * Reads the server's 90-day subscription plan recommendation.
     *
     * Best-effort like [costIntelligence]: any transport or payload failure
     * returns `null` so the screen can show an empty state instead of crashing.
     */
    open fun planRecommendation(): PlanRecommendationResponse? {
        val url = apiUrl("/plan-recommendation") ?: return null
        if (token.isBlank()) return null
        val request = authorized(url).get().build()
        return try {
            client.newCall(request).execute().use { response ->
                if (response.isSuccessful) {
                    json.decodeFromString(
                        PlanRecommendationResponse.serializer(),
                        response.body.string(),
                    )
                } else {
                    null
                }
            }
        } catch (_: IOException) {
            null
        } catch (_: Exception) {
            null
        }
    }

    /**
     * Reads recorded reference price history for one provider.
     *
     * Best-effort like the other analytics endpoints: any failure returns
     * `null` so the screen can show an empty state instead of crashing.
     */
    open fun pricingHistory(provider: String, range: String): List<PricingHistoryPoint>? {
        val url = apiUrl(
            "/pricing-history?provider=${encode(provider)}&range=${encode(range)}",
        ) ?: return null
        if (token.isBlank()) return null
        val request = authorized(url).get().build()
        return try {
            client.newCall(request).execute().use { response ->
                if (response.isSuccessful) {
                    json.decodeFromString(
                        ListSerializer(PricingHistoryPoint.serializer()),
                        response.body.string(),
                    )
                } else {
                    null
                }
            }
        } catch (_: IOException) {
            null
        } catch (_: Exception) {
            null
        }
    }


    /**
     * Updates the tag of one account via `PATCH /api/v1/accounts/{id}`.
     */
    open fun updateAccountTag(accountId: String, tag: String): Boolean {
        val encoded = URLEncoder.encode(accountId, Charsets.UTF_8.name()).replace("+", "%20")
        val url = apiUrl("/accounts/$encoded") ?: return false
        val body = json.encodeToString(
            TagUpdateRequest.serializer(),
            TagUpdateRequest(tag = tag),
        ).toRequestBody(JSON_MEDIA)
        val request = authorized(url).patch(body).build()
        return executeNoContent(request)
    }

    /** Reads the latest local Ollama status reported to the server. */
    open fun localOllama(): LocalOllamaStatusResponse? {
        val url = apiUrl("/local-ollama") ?: return null
        if (token.isBlank()) return null
        val request = authorized(url).get().build()
        return try {
            client.newCall(request).execute().use { response ->
                if (response.isSuccessful) {
                    json.decodeFromString(
                        LocalOllamaStatusResponse.serializer(),
                        response.body.string(),
                    )
                } else {
                    null
                }
            }
        } catch (_: IOException) {
            null
        } catch (_: Exception) {
            null
        }
    }

    /** Reports the local Ollama model list to the server. */
    open fun reportLocalOllama(report: LocalOllamaReportRequest): Boolean {
        val url = apiUrl("/local-ollama/report") ?: return false
        val body = json.encodeToString(LocalOllamaReportRequest.serializer(), report)
            .toRequestBody(JSON_MEDIA)
        val request = authorized(url).post(body).build()
        return executeNoContent(request)
    }

    /** Asks the server to record the current reference prices. */
    open fun recordPricing(): Boolean {
        val url = apiUrl("/admin/record-pricing") ?: return false
        val request = authorized(url).post(EMPTY_BODY).build()
        return executeNoContent(request)
    }

    /**
     * Reads `/api/v1/version`. Returns `null` when the endpoint is missing,
     * unreachable, or returns an unusable payload.
     */
    open fun getServerVersion(): ServerVersion? {
        val url = apiUrl("/version") ?: return null
        val request = authorized(url).get().build()
        return try {
            client.newCall(request).execute().use { response ->
                if (response.isSuccessful) {
                    json.decodeFromString(ServerVersion.serializer(), response.body.string())
                } else {
                    null
                }
            }
        } catch (_: IOException) {
            null
        } catch (_: Exception) {
            null
        }
    }

    /** Lists the server-stored budgets. Failures degrade to an empty list. */
    open fun getBudgets(): List<Budget> {
        val url = apiUrl("/budgets") ?: return emptyList()
        val request = authorized(url).get().build()
        val decoded = call(request) {
            json.decodeFromString(ListSerializer(Budget.serializer()), it)
        }
        return when (decoded) {
            is Raw.Success -> decoded.value
            else -> emptyList()
        }
    }

    /** Creates or replaces one budget on the server. */
    open fun saveBudget(budget: Budget): Boolean {
        val url = apiUrl("/budgets") ?: return false
        val body = json.encodeToString(Budget.serializer(), budget)
            .toRequestBody(JSON_MEDIA)
        val request = authorized(url).post(body).build()
        return executeNoContent(request)
    }

    /** Deletes one budget on the server. */
    open fun deleteBudget(id: String): Boolean {
        val encoded = URLEncoder.encode(id, Charsets.UTF_8.name()).replace("+", "%20")
        val url = apiUrl("/budgets/$encoded") ?: return false
        val request = authorized(url).delete().build()
        return executeNoContent(request)
    }

    /**
     * Downloads a server-generated export (`GET /api/v1/export?format=...`).
     *
     * Any transport error or non-2xx response returns `null`; callers surface
     * the failure instead of generating the document locally.
     */
    open fun downloadExport(format: String): ByteArray? {
        val url = apiUrl("/export?format=${encode(format)}") ?: return null
        if (token.isBlank()) return null
        val request = authorized(url).get().build()
        return try {
            client.newCall(request).execute().use { response ->
                if (response.isSuccessful) response.body.bytes() else null
            }
        } catch (_: IOException) {
            null
        } catch (_: Exception) {
            null
        }
    }

    private fun executeNoContent(request: Request): Boolean {
        if (token.isBlank()) return false
        return try {
            client.newCall(request).execute().use { response ->
                response.isSuccessful
            }
        } catch (_: IOException) {
            false
        } catch (_: Exception) {
            false
        }
    }

    private fun summaryQuery(
        badgeMode: String,
        preferredProvider: String,
        preferredAccountId: String,
    ): String {
        val params = buildList {
            if (badgeMode.isNotEmpty()) add("badge_mode=${encode(badgeMode)}")
            if (preferredProvider.isNotEmpty()) {
                add("preferred_provider=${encode(preferredProvider)}")
            }
            if (preferredAccountId.isNotEmpty()) {
                add("preferred_account_id=${encode(preferredAccountId)}")
            }
        }
        return if (params.isEmpty()) "" else "?" + params.joinToString("&")
    }

    private fun encode(value: String): String =
        URLEncoder.encode(value, Charsets.UTF_8.name()).replace("+", "%20")

    private fun authorized(url: String): Request.Builder = Request.Builder()
        .url(url)
        .header(AUTHORIZATION, "Bearer $token")
        .header("accept", "application/json")

    /**
     * Transport-level result shared by every endpoint. Keeping the HTTP and IO
     * classification in one place is why `summary`, `refreshAll` and `history`
     * cannot disagree about what a 401 or a timeout means.
     */
    private sealed interface Raw<out T> {
        data class Success<out T>(val value: T) : Raw<T>
        data object Unauthorized : Raw<Nothing>
        data object Throttled : Raw<Nothing>
        data class Invalid(val detail: String) : Raw<Nothing>
        data class Unreachable(val reason: String) : Raw<Nothing>
    }

    private fun <T> call(request: Request, decode: (String) -> T): Raw<T> {
        if (token.isBlank()) return Raw.Invalid("no access token configured")

        return try {
            client.newCall(request).execute().use { response ->
                when {
                    response.code == 401 || response.code == 403 -> Raw.Unauthorized
                    response.code == 429 -> Raw.Throttled
                    !response.isSuccessful ->
                        Raw.Invalid("server returned HTTP ${response.code}")
                    else -> Raw.Success(decode(response.body.string()))
                }
            }
        } catch (error: IOException) {
            Raw.Unreachable(error.message?.take(160) ?: error.javaClass.simpleName)
        } catch (error: Exception) {
            // A schema change must be loud in the UI but must never crash the
            // sync loop: an unhandled throw here would kill the worker process.
            Raw.Invalid("unexpected payload: ${error.message?.take(160) ?: "parse error"}")
        }
    }

    /**
     * Turns a user-entered host or URL into an `/api/v1/<path>` endpoint.
     *
     * Accepting a bare host (`stats.example.com`) is deliberate: it is what a
     * person types. The bearer token must never travel over cleartext, so an
     * explicit `http://` URL is honored only for local hosts (loopback,
     * private/link-local LAN, `.local`); any remote host is upgraded to
     * `https://`. Cleartext remains available in the network security config
     * solely for the token-less Local Ollama LAN feature.
     */
    internal fun apiUrl(path: String): String? {
        val base = baseUrl.trim().trimEnd('/')
        if (base.isEmpty()) return null
        val withScheme = if (BASE_HTTP.containsMatchIn(base)) {
            base
        } else {
            val authority = base.substringBefore('/')
            val host = if (authority.startsWith("[")) {
                authority.substringAfter('[').substringBefore(']')
            } else {
                authority.substringBefore(':')
            }
            (if (isLocalHost(host)) "http://" else "https://") + base
        }
        val secured = enforceTlsForRemoteHost(withScheme)
        // Tolerate a URL that already includes the API prefix.
        return if (secured.endsWith("/api/v1")) {
            secured + path
        } else {
            secured + "/api/v1" + path
        }
    }

    /**
     * Upgrades `http://` to `https://` unless the host is local. The API token
     * is sent to this URL on every call, so cleartext to a remote host would
     * leak it.
     */
    private fun enforceTlsForRemoteHost(url: String): String {
        val uri = runCatching { java.net.URI(url) }.getOrNull() ?: return url
        if (!uri.scheme.equals("http", ignoreCase = true)) return url
        val host = uri.host ?: return url
        if (isLocalHost(host)) return url
        return "https://" + url.substringAfter("://")
    }

    private companion object {
        const val AUTHORIZATION = "authorization"

        /**
         * True for hosts where cleartext HTTP is acceptable because no bearer
         * token is exposed beyond the local network segment: loopback,
         * private (RFC 1918) and link-local IPv4, IPv6 loopback/ULA/link-local,
         * and `.local`/`.localhost` names.
         */
        internal fun isLocalHost(host: String): Boolean {
            val normalized = host.trim().trim('[', ']').lowercase()
            if (normalized == "localhost" ||
                normalized.endsWith(".localhost") ||
                normalized.endsWith(".local")
            ) {
                return true
            }
            if (normalized == "::1" ||
                normalized.startsWith("fe8") || normalized.startsWith("fe9") ||
                normalized.startsWith("fea") || normalized.startsWith("feb") ||
                normalized.startsWith("fc") || normalized.startsWith("fd")
            ) {
                return true
            }
            val octets = normalized.split('.')
            if (octets.size == 4) {
                val values = octets.map { it.toIntOrNull() ?: return false }
                if (values.any { it < 0 || it > 255 }) return false
                val first = values[0]
                val second = values[1]
                return first == 127 ||
                    first == 10 ||
                    (first == 172 && second in 16..31) ||
                    (first == 192 && second == 168) ||
                    (first == 169 && second == 254)
            }
            return false
        }

        val JSON = Json {
            ignoreUnknownKeys = true
            coerceInputValues = true
        }

        val JSON_MEDIA = "application/json".toMediaType()

        val EMPTY_BODY = ByteArray(0).toRequestBody(JSON_MEDIA)

        val BASE_HTTP = Regex("^https?://", RegexOption.IGNORE_CASE)

        val DEFAULT = OkHttpClient.Builder()
            .connectTimeout(10, TimeUnit.SECONDS)
            .readTimeout(20, TimeUnit.SECONDS)
            .callTimeout(30, TimeUnit.SECONDS)
            .retryOnConnectionFailure(true)
            .build()
    }
}

/** Minimum server version required by this client. */
const val REQUIRED_SERVER_VERSION = "1.2.0"

@Serializable
private data class TagUpdateRequest(val tag: String)

/** Response of `GET /api/v1/version`. */
@Serializable
data class ServerVersion(
    val version: String = "",
    @SerialName("min_client_version") val minClientVersion: String = "",
    val features: List<String> = emptyList(),
) {
    /** True when this server version satisfies [minimum]. */
    fun isSupported(minimum: String = REQUIRED_SERVER_VERSION): Boolean =
        compareVersions(version, minimum) >= 0
}

/** Compares dotted numeric versions; missing components count as zero. */
internal fun compareVersions(left: String, right: String): Int {
    val leftParts = left.trim().split(".").map { it.toIntOrNull() ?: 0 }
    val rightParts = right.trim().split(".").map { it.toIntOrNull() ?: 0 }
    val size = maxOf(leftParts.size, rightParts.size)
    for (index in 0 until size) {
        val a = leftParts.getOrElse(index) { 0 }
        val b = rightParts.getOrElse(index) { 0 }
        if (a != b) return a.compareTo(b)
    }
    return 0
}
