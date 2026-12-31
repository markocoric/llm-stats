package com.llmstats.android.data

import com.llmstats.android.domain.BudgetConfig
import com.llmstats.android.domain.Summary
import com.llmstats.android.domain.toConfig
import com.llmstats.android.domain.toServerBudget
import java.io.File
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.Json

/**
 * Single source of truth for what every surface renders.
 *
 * The notification and the tile both read [state], so they cannot disagree. The
 * repository is the only writer, and only the sync worker calls
 * [sync] — the UI reads and triggers, never mutates.
 *
 * Cache policy: the last successful summary is kept on disk and is *never*
 * discarded by a failure. A quota number that is 40 minutes old is useful; a
 * blank badge is not, and silently blanking it is how users end up assuming the
 * plan is empty.
 */
class SummaryRepository(
    private val cacheFile: File,
    val settings: SettingsStore,
    private val tokens: TokenProvider,
    private val clientFactory: (url: String, token: String) -> ApiClient = ::ApiClient,
    private val json: Json = Json { ignoreUnknownKeys = true; prettyPrint = false },
) {

    private val mutable = MutableStateFlow<RenderState>(bootState())
    val state: StateFlow<RenderState> = mutable.asStateFlow()

    private val mutableRefreshing = MutableStateFlow(false)

    /**
     * Number of network cycles currently in flight. Two workers can overlap (a
     * periodic run and a one-time "Refresh now"), so the spinner is driven by a
     * count rather than a boolean: the first cycle to finish must not hide the
     * indicator while the other still has a request open.
     */
    private val inFlight = AtomicInteger(0)

    /**
     * True while a network cycle is in flight, or while a refresh has been
     * requested but the worker has not started yet. The status screen drives its
     * pull-to-refresh indicator from this, so the spinner reflects the actual
     * fetch rather than a click: it appears the moment the user asks (see
     * [requestRefresh]) and stops when the last cycle has published its result,
     * whatever the outcome.
     */
    val refreshing: StateFlow<Boolean> = mutableRefreshing.asStateFlow()

    val current: RenderState get() = mutable.value

    /**
     * Marks a user-initiated refresh as pending.
     *
     * The refresh itself is a WorkManager job, so `sync()` runs some time after
     * the tap. Setting the flag here keeps the pull indicator from collapsing and
     * reappearing in between; [sync] clears it once the last cycle ends.
     */
    fun requestRefresh() {
        mutableRefreshing.value = true
    }

    private fun bootState(): RenderState {
        val cached = readCache()
        return when {
            cached != null -> RenderState.Stale(cached, "cold start")
            settings.current.serverUrl.isEmpty() -> RenderState.NotConfigured
            else -> RenderState.Empty
        }
    }

    /** Performs one network cycle and publishes the result. */
    suspend fun sync(reason: String): RenderState = withContext(Dispatchers.IO) {
        inFlight.incrementAndGet()
        mutableRefreshing.value = true
        try {
            val url = settings.current.serverUrl
            val token = tokens.load().orEmpty()

            if (url.isBlank() || token.isBlank()) {
                val next = RenderState.NotConfigured
                publish(next)
                return@withContext next
            }

            val prefs = settings.current
            val outcome = clientFactory(url, token).summary(
                badgeMode = settings.mode.storageKey,
                preferredProvider = prefs.preferredProvider,
                preferredAccountId = prefs.preferredAccountId,
            )
            val next = when (outcome) {
                is ApiClient.Outcome.Success -> {
                    writeCache(outcome.summary)
                    RenderState.Fresh(outcome.summary)
                }

                ApiClient.Outcome.Unauthorized ->
                    // Keep the last numbers visible, but say plainly that they are
                    // no longer being updated.
                    RenderState.Reauth(cachedOrLastKnown())

                ApiClient.Outcome.Throttled ->
                    RenderState.Stale(cachedOrLastKnown(), "refresh throttled")

                is ApiClient.Outcome.Unreachable ->
                    RenderState.Unreachable(cachedOrLastKnown(), outcome.reason)

                is ApiClient.Outcome.Invalid ->
                    RenderState.Invalid(cachedOrLastKnown(), outcome.detail)
            }

            publish(next)
            next
        } finally {
            // Also clears on cancellation, so a stopped worker cannot leave the
            // pull indicator spinning forever. Only the last cycle to finish
            // hides it: a periodic run completing must not stop a one-time
            // refresh that is still in flight.
            if (inFlight.decrementAndGet() == 0) {
                mutableRefreshing.value = false
            }
        }
    }

    private fun publish(next: RenderState) {
        mutable.value = next
    }

    /** Pushes a state into the flow without a network call (settings changes). */
    fun republish() {
        mutable.value = when (val existing = mutable.value) {
            is RenderState.Fresh -> existing
            is RenderState.Stale -> existing
            else -> bootState()
        }
    }

    /**
     * Drops the server-rendered badge from the current summary and cache.
     *
     * Called when badge preferences change so the local fallback renders the
     * new mode immediately instead of showing a badge computed for the old one
     * until the next sync returns a fresh `badge_text`.
     */
    fun invalidateServerBadge() {
        fun strip(summary: Summary): Summary = summary.copy(badgeText = null)

        val next = when (val existing = mutable.value) {
            is RenderState.Fresh -> RenderState.Fresh(strip(existing.summary))
            is RenderState.Stale ->
                RenderState.Stale(existing.summary?.let(::strip), existing.detail)
            is RenderState.Unreachable ->
                RenderState.Unreachable(existing.summary?.let(::strip), existing.reason)
            is RenderState.Reauth -> RenderState.Reauth(existing.summary?.let(::strip))
            is RenderState.Invalid ->
                RenderState.Invalid(existing.summary?.let(::strip), existing.detail)
            else -> return
        }
        mutable.value = next
        next.summaryOrNull?.let(::writeCache)
    }

    private fun cachedOrLastKnown(): Summary? = when (val existing = mutable.value) {
        is RenderState.Fresh -> existing.summary
        is RenderState.Stale -> existing.summary
        is RenderState.Reauth -> existing.summary
        is RenderState.Unreachable -> existing.summary
        is RenderState.Invalid -> existing.summary
        else -> readCache()
    }

    private fun readCache(): Summary? = runCatching {
        if (cacheFile.isFile) {
            json.decodeFromString(Summary.serializer(), cacheFile.readText())
        } else {
            null
        }
    }.getOrNull()

    private fun writeCache(summary: Summary) {
        runCatching {
            cacheFile.parentFile?.mkdirs()
            cacheFile.writeText(json.encodeToString(Summary.serializer(), summary))
        }
    }

    /**
     * Synchronises budgets with the server: pulls the server list when it has
     * entries, otherwise uploads the local budgets so a first run migrates them.
     */
    suspend fun syncBudgets() = withContext(Dispatchers.IO) {
        val url = settings.current.serverUrl
        val token = tokens.load().orEmpty()
        if (url.isBlank() || token.isBlank()) return@withContext
        val client = clientFactory(url, token)
        val remote = client.getBudgets()
        if (remote.isNotEmpty()) {
            settings.replaceBudgets(remote.map { it.toConfig() })
        } else {
            val local = settings.current.budgets
            for (budget in local) {
                client.saveBudget(budget.toServerBudget())
            }
        }
    }

    /** Persists one budget on the server. */
    suspend fun saveBudget(budget: BudgetConfig): Boolean = withContext(Dispatchers.IO) {
        val url = settings.current.serverUrl
        val token = tokens.load().orEmpty()
        if (url.isBlank() || token.isBlank()) return@withContext false
        clientFactory(url, token).saveBudget(budget.toServerBudget())
    }

    /** Deletes one budget on the server. */
    suspend fun deleteBudget(id: String): Boolean = withContext(Dispatchers.IO) {
        val url = settings.current.serverUrl
        val token = tokens.load().orEmpty()
        if (url.isBlank() || token.isBlank()) return@withContext false
        clientFactory(url, token).deleteBudget(id)
    }

    /**
     * Fetches a server-generated export body, or `null` when the server is
     * older (404), unreachable or not configured so the caller falls back to
     * local generation.
     */
    suspend fun downloadExport(format: String): ByteArray? = withContext(Dispatchers.IO) {
        val url = settings.current.serverUrl
        val token = tokens.load().orEmpty()
        if (url.isBlank() || token.isBlank()) return@withContext null
        clientFactory(url, token).downloadExport(format)
    }

    /** Clears stored numbers and credentials, used by the settings action. */
    fun signOut() {
        (tokens as? TokenStore)?.clear()
        runCatching { cacheFile.delete() }
        publish(RenderState.NotConfigured)
    }
}

/**
 * What a surface should show.
 *
 * Every failure state carries the last known [Summary] so the badge keeps a
 * number instead of going blank; `null` means there has never been a successful
 * sync on this device.
 */
sealed interface RenderState {
    data class Fresh(val summary: Summary) : RenderState
    data class Stale(val summary: Summary?, val detail: String) : RenderState
    data class Unreachable(val summary: Summary?, val reason: String) : RenderState
    data class Reauth(val summary: Summary?) : RenderState
    data class Invalid(val summary: Summary?, val detail: String) : RenderState
    data object Empty : RenderState
    data object NotConfigured : RenderState
}

/** The summary to render, if any. */
val RenderState.summaryOrNull: Summary?
    get() = when (this) {
        is RenderState.Fresh -> summary
        is RenderState.Stale -> summary
        is RenderState.Unreachable -> summary
        is RenderState.Reauth -> summary
        is RenderState.Invalid -> summary
        else -> null
    }

/** True when the numbers came from this sync rather than from a cache. */
val RenderState.isFresh: Boolean get() = this is RenderState.Fresh
