package com.llmstats.android.data

import com.llmstats.android.domain.HistoryRange
import java.io.File
import kotlinx.coroutines.runBlocking
import mockwebserver3.MockResponse
import mockwebserver3.MockWebServer
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

/**
 * The loader is the one place that turns [HistoryRange] into the server's
 * `range=` query. Driving it against a real MockWebServer also exercises the
 * default `::ApiClient` factory, so a broken constructor reference would fail
 * here rather than only on a device.
 */
class HistoryLoaderTest {

    private lateinit var server: MockWebServer

    @Before
    fun setUp() {
        server = MockWebServer()
        server.start()
    }

    @After
    fun tearDown() {
        server.close()
    }

    @Test
    fun everyRangeHitsItsOwnQuery() = runBlocking {
        val dir = File.createTempFile("llmstats", "").apply { delete(); mkdirs() }
        val settings = SettingsStore(File(dir, "settings.json"))
        settings.update { it.copy(serverUrl = server.url("/").toString().trimEnd('/')) }
        val loader = HistoryLoader(settings, TokenProvider { "t" })

        for (range in HistoryRange.entries) {
            server.enqueue(
                MockResponse.Builder()
                    .code(200)
                    .body("""{"account_id":"a1","range":"${range.query}","points":[]}""")
                    .build(),
            )

            val outcome = loader.load("a1", range)
            assertTrue(
                "expected Success for ${range.query}, got $outcome",
                outcome is ApiClient.HistoryOutcome.Success,
            )
            assertEquals(
                "/api/v1/accounts/a1/history?range=${range.query}",
                server.takeRequest().target,
            )
        }
    }

    @Test
    fun defaultIsSevenDays() {
        assertEquals("7d", HistoryRange.DEFAULT.query)
    }
}
