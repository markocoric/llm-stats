package com.llmstats.android.data

import com.llmstats.android.domain.HistoryRange
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext

/**
 * Loads one account's balance history off the main thread.
 *
 * Deliberately *not* a repository with a `StateFlow`: history is a one-shot read
 * with no cache (a fresh install legitimately has no 30d data yet), so a flow and
 * on-disk persistence would add state that can only go stale. The sequence
 * guard that protects against out-of-order range responses lives in the screen,
 * closest to the state it protects.
 *
 * Transient transport failures ([ApiClient.HistoryOutcome.Unreachable],
 * [ApiClient.HistoryOutcome.Throttled]) are retried twice with 2 s and 4 s
 * backoff. Credentials and payload failures are final: a wrong token or a
 * changed API cannot fix itself, so retrying only delays the error message.
 *
 * `clientFactory` is injectable for tests, mirroring [SummaryRepository].
 * `pause` is the same seam for the backoff sleep, so the retry test does not have
 * to wait six real seconds.
 */
class HistoryLoader(
    private val settings: SettingsStore,
    private val tokens: TokenProvider,
    private val clientFactory: (url: String, token: String) -> ApiClient = ::ApiClient,
    private val pause: suspend (Long) -> Unit = { delay(it) },
) {
    suspend fun load(accountId: String, range: HistoryRange): ApiClient.HistoryOutcome =
        withContext(Dispatchers.IO) {
            val client = clientFactory(settings.current.serverUrl, tokens.load().orEmpty())
            var outcome = client.history(accountId, range.query)

            // Retry transient errors with exponential backoff. A successful payload
            // is final even when it contains gaps: the server stores one snapshot
            // per interval, so re-asking cannot fill a slot that was never recorded.
            var attempt = 0
            while (attempt < MAX_RETRIES && isTransient(outcome)) {
                attempt++
                pause((1L shl attempt) * 1000L) // 2 s, then 4 s
                outcome = client.history(accountId, range.query)
            }

            outcome
        }

    private fun isTransient(outcome: ApiClient.HistoryOutcome): Boolean = when (outcome) {
        is ApiClient.HistoryOutcome.Unreachable -> true
        ApiClient.HistoryOutcome.Throttled -> true
        else -> false
    }

    private companion object {
        const val MAX_RETRIES = 2
    }
}
