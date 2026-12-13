package com.llmstats.android.data

import com.llmstats.android.domain.HistoryRange
import com.llmstats.android.domain.HistoryResponse
import java.io.File
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Backoff policy of [HistoryLoader].
 *
 * The fake records every call and the injected `pause` records every requested
 * delay, so the test proves both the retry count *and* the 2 s/4 s schedule
 * without waiting six real seconds.
 */
class HistoryLoaderRetryTest {

    @Test
    fun unreachableIsRetriedTwiceThenSucceeds() = runTest {
        val client = FakeClient(
            ApiClient.HistoryOutcome.Unreachable("connect timed out"),
            ApiClient.HistoryOutcome.Unreachable("connect timed out"),
            success(),
        )
        val delays = mutableListOf<Long>()

        val outcome = loader(client, delays).load("a1", HistoryRange.DEFAULT)

        assertTrue("expected the third attempt to succeed, got $outcome", outcome is ApiClient.HistoryOutcome.Success)
        assertEquals(3, client.calls)
        assertEquals(listOf(2_000L, 4_000L), delays)
    }

    @Test
    fun throttledIsRetried() = runTest {
        val client = FakeClient(ApiClient.HistoryOutcome.Throttled, success())
        val delays = mutableListOf<Long>()

        val outcome = loader(client, delays).load("a1", HistoryRange.DEFAULT)

        assertTrue(outcome is ApiClient.HistoryOutcome.Success)
        assertEquals(2, client.calls)
        assertEquals(listOf(2_000L), delays)
    }

    @Test
    fun retriesStopAfterTwoAttempts() = runTest {
        val client = FakeClient(
            ApiClient.HistoryOutcome.Unreachable("offline"),
            ApiClient.HistoryOutcome.Unreachable("offline"),
            ApiClient.HistoryOutcome.Unreachable("offline"),
        )
        val delays = mutableListOf<Long>()

        val outcome = loader(client, delays).load("a1", HistoryRange.DEFAULT)

        assertTrue(outcome is ApiClient.HistoryOutcome.Unreachable)
        assertEquals(3, client.calls)
        assertEquals(listOf(2_000L, 4_000L), delays)
    }

    @Test
    fun unauthorizedIsFinal() = runTest {
        val client = FakeClient(ApiClient.HistoryOutcome.Unauthorized)
        val delays = mutableListOf<Long>()

        loader(client, delays).load("a1", HistoryRange.DEFAULT)

        assertEquals(1, client.calls)
        assertTrue("a rejected token must not be retried", delays.isEmpty())
    }

    @Test
    fun invalidIsFinal() = runTest {
        val client = FakeClient(ApiClient.HistoryOutcome.Invalid("unexpected payload"))
        val delays = mutableListOf<Long>()

        loader(client, delays).load("a1", HistoryRange.DEFAULT)

        assertEquals(1, client.calls)
        assertTrue("an unusable payload must not be retried", delays.isEmpty())
    }

    private fun loader(client: ApiClient, delays: MutableList<Long>): HistoryLoader {
        val dir = File.createTempFile("llmstats", "").apply { delete(); mkdirs() }
        val settings = SettingsStore(File(dir, "settings.json"))
        settings.update { it.copy(serverUrl = "https://example.invalid") }
        return HistoryLoader(
            settings = settings,
            tokens = TokenProvider { "token" },
            clientFactory = { _, _ -> client },
            // Never sleep in a unit test; the requested durations are asserted.
            pause = { delays += it },
        )
    }

    private fun success(): ApiClient.HistoryOutcome.Success = ApiClient.HistoryOutcome.Success(
        HistoryResponse(accountId = "a1", range = HistoryRange.DEFAULT.query),
    )

    /**
     * Replays [outcomes] in order. An extra call is a test failure, not a repeated
     * response: it would mean the loader retried more often than the policy allows.
     */
    private class FakeClient(vararg outcomes: ApiClient.HistoryOutcome) :
        ApiClient("https://example.invalid", "token") {

        private val pending = ArrayDeque(outcomes.toList())

        var calls = 0
            private set

        override fun history(accountId: String, range: String): ApiClient.HistoryOutcome {
            calls++
            return pending.removeFirstOrNull()
                ?: error("unexpected history call #$calls")
        }
    }
}
