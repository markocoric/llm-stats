package com.llmstats.android.data

import com.llmstats.android.domain.HistoryRange
import kotlinx.coroutines.Dispatchers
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
 * `clientFactory` is injectable for tests, mirroring [SummaryRepository].
 */
class HistoryLoader(
    private val settings: SettingsStore,
    private val tokens: TokenProvider,
    private val clientFactory: (url: String, token: String) -> ApiClient = ::ApiClient,
) {
    suspend fun load(accountId: String, range: HistoryRange): ApiClient.HistoryOutcome =
        withContext(Dispatchers.IO) {
            clientFactory(settings.current.serverUrl, tokens.load().orEmpty())
                .history(accountId, range.query)
        }
}
