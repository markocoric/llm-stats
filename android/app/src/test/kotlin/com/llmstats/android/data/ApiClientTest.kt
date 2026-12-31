package com.llmstats.android.data

import com.llmstats.android.domain.AccountSummary
import com.llmstats.android.domain.Snapshot
import com.llmstats.android.domain.Summary
import java.io.File
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import okhttp3.OkHttpClient
import mockwebserver3.MockResponse
import mockwebserver3.MockWebServer
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

/**
 * Request classification and cache policy.
 *
 * The interesting part is not that a 200 parses; it is that a 401 or a timeout
 * leaves the last known numbers in place. A badge that blanks on a transient
 * network failure reads as "quota exhausted" and is worse than no badge.
 */
class ApiClientTest {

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

    private val summaryJson = """
        {
          "generated_at": "2026-12-09T09:00:00Z",
          "totals_by_currency": {"USD": 7.56},
          "has_warnings": false,
          "accounts": [{
            "id": "a1", "label": "Ollama Personal", "provider": "ollama",
            "enabled": true, "sort_order": 0, "warn_threshold": null, "is_warning": false,
            "latest": {
              "fetched_at": "2026-12-09T09:00:00Z", "status": "ok",
              "error_message": null, "unit": "PERCENT", "remaining": 82.68,
              "limit_total": 100.0, "used": 17.32, "secondary_balance": null,
              "secondary_label": null, "reset_at": "2026-12-09T15:00:00Z",
              "usage_24h_usd": null, "usage_24h_tokens": null,
              "windows": [{"label": "Weekly", "unit": "PERCENT", "remaining": 74.89,
                           "limit_total": 100.0, "used": 25.11,
                           "reset_at": "2026-12-14T00:00:00Z"}]
            }
          }]
        }
    """.trimIndent()

    private fun client(token: String = "test-token") =
        ApiClient(server.url("/").toString().trimEnd('/'), token)

    @Test
    fun successParsesWindowsAndTotals() {
        server.enqueue(MockResponse.Builder().code(200).body(summaryJson).build())

        val outcome = client().summary()

        assertTrue("expected Success, got $outcome", outcome is ApiClient.Outcome.Success)
        val summary = (outcome as ApiClient.Outcome.Success).summary
        assertEquals(1, summary.accounts.size)
        assertEquals(82.68, summary.accounts.first().latest?.remaining!!, 0.0001)
        assertEquals("Weekly", summary.accounts.first().latest?.windows?.first()?.label)
        assertEquals(7.56, summary.totalsByCurrency["USD"]!!, 0.0001)

        val request = server.takeRequest()
        assertEquals("Bearer test-token", request.headers["authorization"])
        assertEquals("/api/v1/summary", request.target)
    }

    @Test
    fun summarySendsBadgePreferencesAsQueryParameters() {
        server.enqueue(MockResponse.Builder().code(200).body(summaryJson).build())

        val outcome = client().summary(
            badgeMode = "preferredProvider",
            preferredProvider = "qwen_token_plan",
            preferredAccountId = "a1 a&b",
        )

        assertTrue("expected Success, got $outcome", outcome is ApiClient.Outcome.Success)
        val target = server.takeRequest().target
        assertTrue(target, target.contains("badge_mode=preferredProvider"))
        assertTrue(target, target.contains("preferred_provider=qwen_token_plan"))
        assertTrue(target, target.contains("preferred_account_id=a1%20a%26b"))
    }

    @Test
    fun serverBadgeTextIsDecodedWhenPresent() {
        val withBadge = summaryJson.replace(
            "\"has_warnings\": false,",
            "\"has_warnings\": false, \"badge_text\": \"O 83%\",",
        )
        server.enqueue(MockResponse.Builder().code(200).body(withBadge).build())

        val outcome = client().summary()

        assertTrue("expected Success, got $outcome", outcome is ApiClient.Outcome.Success)
        assertEquals("O 83%", (outcome as ApiClient.Outcome.Success).summary.badgeText)
    }

    @Test
    fun unauthorizedIsClassifiedSeparatelyFromNetworkFailure() {
        for (code in listOf(401, 403)) {
            server.enqueue(
                MockResponse.Builder()
                    .code(code)
                    .body("{\"error\":\"x\"}")
                    .build(),
            )
            assertEquals(ApiClient.Outcome.Unauthorized, client().summary())
        }
    }

    @Test
    fun throttlingIsReportedWithoutRetrying() {
        server.enqueue(MockResponse.Builder().code(429).build())
        assertEquals(ApiClient.Outcome.Throttled, client().summary())
    }

    @Test
    fun server500BecomesInvalidNotCrash() {
        server.enqueue(MockResponse.Builder().code(500).body("boom").build())
        val outcome = client().summary()
        assertTrue(outcome is ApiClient.Outcome.Invalid)
        assertTrue((outcome as ApiClient.Outcome.Invalid).detail.contains("500"))
    }

    @Test
    fun malformedPayloadBecomesInvalidAndNeverThrows() {
        server.enqueue(MockResponse.Builder().code(200).body("<html>login</html>").build())
        assertTrue(client().summary() is ApiClient.Outcome.Invalid)
    }

    @Test
    fun unknownFieldsAreTolerated() {
        // A newer server adding fields must not break an installed client.
        val extended = summaryJson.replace(
            "\"has_warnings\": false,",
            "\"has_warnings\": false, \"future_field\": {\"a\": 1},",
        )
        server.enqueue(MockResponse.Builder().code(200).body(extended).build())
        assertTrue(client().summary() is ApiClient.Outcome.Success)
    }

    @Test
    fun missingWindowsFieldDecodesToEmptyList() {
        val stripped = Regex(",\\s*\"windows\":\\s*\\[[^]]*]").replace(summaryJson, "")
        server.enqueue(MockResponse.Builder().code(200).body(stripped).build())

        val outcome = client().summary()
        assertTrue(outcome is ApiClient.Outcome.Success)
        assertEquals(
            emptyList<Any>(),
            (outcome as ApiClient.Outcome.Success).summary.accounts.first().latest?.windows,
        )
    }

    @Test
    fun blankTokenNeverTouchesTheNetwork() {
        val outcome = client(token = "  ").summary()
        assertTrue(outcome is ApiClient.Outcome.Invalid)
        assertEquals(0, server.requestCount)
    }

    @Test
    fun bareHostIsNormalizedToHttpsApiPath() {
        val api = ApiClient("stats.example.com", "t")
        assertEquals("https://stats.example.com/api/v1/summary", api.apiUrl("/summary"))
        assertEquals("https://x.test/api/v1/refresh", ApiClient("https://x.test", "t").apiUrl("/refresh"))
        // An already-suffixed base must not double the prefix.
        assertEquals(
            "https://x.test/api/v1/summary",
            ApiClient("https://x.test/api/v1", "t").apiUrl("/summary"),
        )
    }

    @Test
    fun bareLocalHostDefaultsToHttp() {
        assertEquals(
            "http://192.168.1.10:8080/api/v1/summary",
            ApiClient("192.168.1.10:8080", "t").apiUrl("/summary"),
        )
        assertEquals(
            "http://localhost:8080/api/v1/summary",
            ApiClient("localhost:8080", "t").apiUrl("/summary"),
        )
    }

    @Test
    fun remoteHttpUrlIsUpgradedToHttps() {
        // The bearer token must never travel over cleartext to a remote host.
        assertEquals(
            "https://stats.example.com/api/v1/summary",
            ApiClient("http://stats.example.com", "t").apiUrl("/summary"),
        )
        assertEquals(
            "https://8.8.8.8:8080/api/v1/summary",
            ApiClient("http://8.8.8.8:8080", "t").apiUrl("/summary"),
        )
    }

    @Test
    fun localHttpUrlIsKeptForLoopbackLanAndLocalNames() {
        for (host in listOf(
            "http://localhost:8080",
            "http://127.0.0.1:8080",
            "http://[::1]:8080",
            "http://192.168.1.10:8080",
            "http://10.0.0.5",
            "http://172.16.0.2",
            "http://169.254.1.1",
            "http://printer.local",
        )) {
            val url = ApiClient(host, "t").apiUrl("/summary")
            assertTrue("$host should stay cleartext", url!!.startsWith("http://"))
        }
    }

    @Test
    fun unreachableHostIsClassifiedAsUnreachable() {
        // Port 1 is never listening; the call must return, not throw.
        val outcome = ApiClient("http://127.0.0.1:1", "t", OkHttpClient.Builder().build())
            .summary()
        assertTrue(
            "expected Unreachable, got $outcome",
            outcome is ApiClient.Outcome.Unreachable,
        )
    }

    // ---------------------------------------------------------------- export

    @Test
    fun downloadExportSendsFormatQueryAndReturnsBodyBytes() {
        server.enqueue(
            MockResponse.Builder()
                .code(200)
                .body("id,label,provider,enabled\n")
                .build(),
        )

        val bytes = client().downloadExport("csv")

        assertEquals("id,label,provider,enabled\n", bytes?.decodeToString())
        val request = server.takeRequest()
        assertEquals("Bearer test-token", request.headers["authorization"])
        assertEquals("/api/v1/export?format=csv", request.target)
    }

    @Test
    fun downloadExportUsesJsonQuery() {
        server.enqueue(MockResponse.Builder().code(200).body("{}").build())

        assertEquals("{}", client().downloadExport("json")?.decodeToString())
        assertEquals("/api/v1/export?format=json", server.takeRequest().target)
    }

    @Test
    fun downloadExportReturnsNullOn404SoCallerFallsBack() {
        server.enqueue(MockResponse.Builder().code(404).body("not found").build())

        assertNull(client().downloadExport("json"))
    }

    @Test
    fun downloadExportReturnsNullOnServerErrorAndBlankToken() {
        server.enqueue(MockResponse.Builder().code(500).body("boom").build())
        assertNull(client().downloadExport("json"))

        assertNull(client(token = "  ").downloadExport("json"))
        assertEquals(1, server.requestCount)
    }

    // --------------------------------------------------------------- history

    private val historyJson = """
        {
          "account_id": "a1",
          "range": "7d",
          "points": [
            {
              "fetched_at": "2026-12-09T07:00:00Z", "status": "ok",
              "error_message": null, "unit": "PERCENT", "remaining": 80.0,
              "limit_total": 100.0, "used": 20.0,
              "usage_24h_usd": null, "usage_24h_tokens": null,
              "windows": []
            },
            {
              "fetched_at": "2026-12-09T08:00:00Z", "status": "error",
              "error_message": "timeout", "unit": "PERCENT", "remaining": null,
              "limit_total": null, "used": null,
              "usage_24h_usd": null, "usage_24h_tokens": null,
              "windows": []
            }
          ]
        }
    """.trimIndent()

    @Test
    fun historyBuildsAccountPathAndDecodesPointsAsSnapshots() {
        server.enqueue(MockResponse.Builder().code(200).body(historyJson).build())

        val outcome = client().history("a1", "7d")

        assertTrue("expected Success, got $outcome", outcome is ApiClient.HistoryOutcome.Success)
        val history = (outcome as ApiClient.HistoryOutcome.Success).history
        assertEquals("a1", history.accountId)
        assertEquals("7d", history.range)
        assertEquals(2, history.points.size)
        assertEquals(80.0, history.points[0].remaining!!, 0.0001)
        assertTrue(history.points[0].isOK)
        assertFalse(history.points[1].isOK)
        assertEquals("timeout", history.points[1].errorMessage)

        val request = server.takeRequest()
        assertEquals("Bearer test-token", request.headers["authorization"])
        assertEquals("/api/v1/accounts/a1/history?range=7d", request.target)
    }

    @Test
    fun historyEncodesTheAccountIdIntoOnePathSegment() {
        server.enqueue(MockResponse.Builder().code(200).body(historyJson).build())

        // Not a UUID: an id must never be able to walk out of /accounts/<id>/.
        client().history("a b/c", "7d")

        assertEquals(
            "/api/v1/accounts/a%20b%2Fc/history?range=7d",
            server.takeRequest().target,
        )
    }

    @Test
    fun historyReusesTheSharedHttpClassification() {
        for (code in listOf(401, 403)) {
            server.enqueue(MockResponse.Builder().code(code).build())
            assertEquals(
                ApiClient.HistoryOutcome.Unauthorized,
                client().history("a1", "24h"),
            )
        }
        server.enqueue(MockResponse.Builder().code(429).build())
        assertEquals(ApiClient.HistoryOutcome.Throttled, client().history("a1", "30d"))

        server.enqueue(MockResponse.Builder().code(500).body("boom").build())
        val invalid = client().history("a1", "7d")
        assertTrue(invalid is ApiClient.HistoryOutcome.Invalid)
        assertTrue((invalid as ApiClient.HistoryOutcome.Invalid).detail.contains("500"))
    }

    @Test
    fun historyMalformedPayloadIsInvalidAndNeverThrows() {
        server.enqueue(MockResponse.Builder().code(200).body("<html>login</html>").build())
        assertTrue(client().history("a1", "7d") is ApiClient.HistoryOutcome.Invalid)
    }

    @Test
    fun historyToleratesUnknownPointFields() {
        val extended = historyJson.replace(
            "\"windows\": []",
            "\"windows\": [], \"future_field\": 1",
        )
        server.enqueue(MockResponse.Builder().code(200).body(extended).build())
        assertTrue(client().history("a1", "7d") is ApiClient.HistoryOutcome.Success)
    }

    @Test
    fun historyBlankTokenNeverTouchesTheNetwork() {
        val outcome = client(token = " ").history("a1", "7d")
        assertTrue(outcome is ApiClient.HistoryOutcome.Invalid)
        assertEquals(0, server.requestCount)
    }

    // ------------------------------------------------------------- analytics

    private val analyticsJson = """
        {
          "range": "7d",
          "total_spend_usd": 10.0,
          "total_tokens": 700,
          "daily_data": [
            {"date": "2026-12-30", "spend_usd": 3.0, "tokens": 200},
            {"date": "2026-12-31", "spend_usd": 7.0, "tokens": 500}
          ],
          "provider_breakdown": [
            {"provider": "deepseek", "spend_usd": 5.0, "percentage": 50.0},
            {"provider": "mistral", "spend_usd": 5.0, "percentage": 50.0}
          ]
        }
    """.trimIndent()

    @Test
    fun analyticsRequestsRangeAndDecodesAggregates() {
        server.enqueue(MockResponse.Builder().code(200).body(analyticsJson).build())

        val analytics = requireNotNull(client().analytics("7d"))

        assertEquals("7d", analytics.range)
        assertEquals(10.0, analytics.totalSpendUsd, 0.0001)
        assertEquals(700L, analytics.totalTokens)
        assertEquals(2, analytics.dailyData.size)
        assertEquals("2026-12-30", analytics.dailyData.first().date)
        assertEquals(3.0, analytics.dailyData.first().spendUsd, 0.0001)
        assertEquals(2, analytics.providerBreakdown.size)
        assertEquals("deepseek", analytics.providerBreakdown.first().provider)
        assertEquals(50.0, analytics.providerBreakdown.first().percentage, 0.0001)

        val request = server.takeRequest()
        assertEquals("Bearer test-token", request.headers["authorization"])
        assertEquals("/api/v1/analytics?range=7d", request.target)
    }

    @Test
    fun analyticsReturnsNullOnUnusableResponseAndBlankToken() {
        server.enqueue(MockResponse.Builder().code(500).body("boom").build())
        assertNull(client().analytics("7d"))

        server.enqueue(MockResponse.Builder().code(200).body("<html>login</html>").build())
        assertNull(client().analytics("7d"))

        assertNull(client(token = " ").analytics("7d"))
        assertEquals(2, server.requestCount)
    }

    // ------------------------------------------------------ cost intelligence

    private val costIntelligenceJson = """
        {
          "period": "30d",
          "total_spend": 21.0,
          "total_tokens": 1500000,
          "providers": [
            {
              "name": "mistral",
              "your_cost_per_m": 20.0,
              "market_avg_per_m": 10.0,
              "diff_percentage": 100.0,
              "status": "expensive",
              "recommendation": "Expensive: Consider switching to DeepSeek."
            },
            {
              "name": "deepseek",
              "your_cost_per_m": 2.0,
              "market_avg_per_m": 1.5,
              "diff_percentage": 33.33,
              "status": "good",
              "recommendation": null
            }
          ]
        }
    """.trimIndent()

    @Test
    fun costIntelligenceDecodesProviderComparison() {
        server.enqueue(MockResponse.Builder().code(200).body(costIntelligenceJson).build())

        val cost = requireNotNull(client().costIntelligence())

        assertEquals("30d", cost.period)
        assertEquals(21.0, cost.totalSpend, 0.0001)
        assertEquals(1_500_000L, cost.totalTokens)
        assertEquals(2, cost.providers.size)
        assertEquals("mistral", cost.providers.first().name)
        assertEquals(20.0, cost.providers.first().yourCostPerM, 0.0001)
        assertEquals(10.0, cost.providers.first().marketAvgPerM, 0.0001)
        assertEquals("expensive", cost.providers.first().status)
        assertEquals(
            "Expensive: Consider switching to DeepSeek.",
            cost.providers.first().recommendation,
        )
        assertNull(cost.providers[1].recommendation)

        val request = server.takeRequest()
        assertEquals("Bearer test-token", request.headers["authorization"])
        assertEquals("/api/v1/cost-intelligence", request.target)
    }

    @Test
    fun costIntelligenceReturnsNullOnUnusableResponse() {
        server.enqueue(MockResponse.Builder().code(500).body("boom").build())
        assertNull(client().costIntelligence())

        assertNull(client(token = " ").costIntelligence())
        assertEquals(1, server.requestCount)
    }
}

/**
 * Repository cache behaviour: the point is what a failure does *not* do.
 */
class SummaryRepositoryCacheTest {

    private fun tempDir(): File = File.createTempFile("llmstats", "").apply { delete(); mkdirs() }

    private fun repository(
        dir: File,
        token: String?,
        outcome: ApiClient.Outcome,
    ): Pair<SummaryRepository, SettingsStore> {
        val settings = SettingsStore(File(dir, "settings.json"))
        val repository = SummaryRepository(
            cacheFile = File(dir, "cache.json"),
            settings = settings,
            tokens = { token },
            clientFactory = { _, _ -> FakeClient(outcome) },
        )
        return repository to settings
    }

    private class FakeClient(private val outcome: ApiClient.Outcome) :
        ApiClient("https://ignored", "ignored") {
        override fun summary(
            badgeMode: String,
            preferredProvider: String,
            preferredAccountId: String,
        ): Outcome = outcome
    }

    @Test
    fun emptyTokenMeansNotConfiguredAndNeverCallsTheNetwork() =
        kotlinx.coroutines.runBlocking {
            val dir = tempDir()
            val (repository, settings) = repository(dir, token = null, outcome = fakeSuccess())
            settings.update { it.copy(serverUrl = "https://x.test") }

            assertEquals(RenderState.NotConfigured, repository.sync("boot"))
        }

    @Test
    fun successBecomesFreshAndWritesCache() = kotlinx.coroutines.runBlocking {
        val dir = tempDir()
        val (repository, settings) = repository(dir, "t", fakeSuccess())
        settings.update { it.copy(serverUrl = "https://x.test") }

        val state = repository.sync("manual")
        assertTrue(state is RenderState.Fresh)
        assertTrue("cache file must be written", File(dir, "cache.json").isFile)
    }

    @Test
    fun unauthorizedKeepsLastKnownNumbers() = kotlinx.coroutines.runBlocking {
        val dir = tempDir()
        val (repository, settings) = repository(dir, "t", fakeSuccess())
        settings.update { it.copy(serverUrl = "https://x.test") }
        repository.sync("first")

        val failing = SummaryRepository(
            cacheFile = File(dir, "cache.json"),
            settings = settings,
            tokens = { "t" },
            clientFactory = { _, _ -> FakeClient(ApiClient.Outcome.Unauthorized) },
        )
        val state = failing.sync("second")

        assertTrue("expected Reauth, got $state", state is RenderState.Reauth)
        val kept = (state as RenderState.Reauth).summary
        assertEquals("a1", kept?.accounts?.firstOrNull()?.id)
        assertTrue("cache file must survive a bad token", File(dir, "cache.json").isFile)
    }

    @Test
    fun unreachableKeepsCacheToo() = kotlinx.coroutines.runBlocking {
        val dir = tempDir()
        val (repository, settings) = repository(dir, "t", fakeSuccess())
        settings.update { it.copy(serverUrl = "https://x.test") }
        repository.sync("first")

        val failing = SummaryRepository(
            cacheFile = File(dir, "cache.json"),
            settings = settings,
            tokens = { "t" },
            clientFactory = { _, _ ->
                FakeClient(ApiClient.Outcome.Unreachable("connection refused"))
            },
        )
        val state = failing.sync("second")

        assertTrue(state is RenderState.Unreachable)
        assertEquals("a1", (state as RenderState.Unreachable).summary?.accounts?.first()?.id)
    }

    @Test
    fun signOutClearsCacheAndState() = kotlinx.coroutines.runBlocking {
        val dir = tempDir()
        val (repository, settings) = repository(dir, "t", fakeSuccess())
        settings.update { it.copy(serverUrl = "https://x.test") }
        repository.sync("first")

        repository.signOut()

        assertTrue("cache file must be deleted", !File(dir, "cache.json").exists())
        assertEquals(RenderState.NotConfigured, repository.current)
    }

    @Test
    fun refreshingTracksTheNetworkCycle() = kotlinx.coroutines.runBlocking {
        val started = CountDownLatch(1)
        val gate = CountDownLatch(1)
        val dir = tempDir()
        val settings = SettingsStore(File(dir, "settings.json"))
        settings.update { it.copy(serverUrl = "https://x.test") }
        val repository = SummaryRepository(
            cacheFile = File(dir, "cache.json"),
            settings = settings,
            tokens = { "t" },
            clientFactory = { _, _ ->
                object : ApiClient("https://ignored", "ignored") {
                    override fun summary(
                        badgeMode: String,
                        preferredProvider: String,
                        preferredAccountId: String,
                    ): Outcome {
                        started.countDown()
                        gate.await()
                        return fakeSuccess()
                    }
                }
            },
        )
        assertFalse(repository.refreshing.value)

        val job = launch(Dispatchers.IO) { repository.sync("manual") }
        assertTrue(started.await(5, TimeUnit.SECONDS))
        assertTrue(
            "the pull indicator must be on while the fetch runs",
            repository.refreshing.value,
        )

        gate.countDown()
        job.join()
        assertFalse(
            "the pull indicator must stop when the cycle ends",
            repository.refreshing.value,
        )
    }

    @Test
    fun requestRefreshShowsTheSpinnerBeforeTheWorkerStarts() = kotlinx.coroutines.runBlocking {
        val dir = tempDir()
        val (repository, settings) = repository(dir, "t", fakeSuccess())
        settings.update { it.copy(serverUrl = "https://x.test") }
        assertFalse(repository.refreshing.value)

        // The tap only enqueues a WorkManager job; the indicator must not wait
        // for the worker, or it collapses and reappears.
        repository.requestRefresh()
        assertTrue("the indicator must appear on the tap", repository.refreshing.value)

        repository.sync("manual")
        assertFalse(
            "the indicator must stop when the requested cycle ends",
            repository.refreshing.value,
        )
    }

    @Test
    fun overlappingSyncsKeepTheSpinnerUntilTheLastOneEnds() = kotlinx.coroutines.runBlocking {
        val dir = tempDir()
        val settings = SettingsStore(File(dir, "settings.json"))
        settings.update { it.copy(serverUrl = "https://x.test") }
        val nextCall = AtomicInteger(0)
        val started = CountDownLatch(2)
        val oneReturned = CountDownLatch(1)
        val gates = List(2) { CountDownLatch(1) }
        val repository = SummaryRepository(
            cacheFile = File(dir, "cache.json"),
            settings = settings,
            tokens = { "t" },
            clientFactory = { _, _ ->
                object : ApiClient("https://ignored", "ignored") {
                    override fun summary(
                        badgeMode: String,
                        preferredProvider: String,
                        preferredAccountId: String,
                    ): Outcome {
                        val index = nextCall.getAndIncrement()
                        started.countDown()
                        gates[index].await()
                        oneReturned.countDown()
                        return fakeSuccess()
                    }
                }
            },
        )

        val first = launch(Dispatchers.IO) { repository.sync("periodic") }
        val second = launch(Dispatchers.IO) { repository.sync("manual") }
        assertTrue(started.await(5, TimeUnit.SECONDS))
        assertTrue(repository.refreshing.value)

        // Let one cycle finish while the other still holds a request open: the
        // indicator must stay on until the second one ends too.
        gates[0].countDown()
        assertTrue(oneReturned.await(5, TimeUnit.SECONDS))
        val until = System.currentTimeMillis() + 500
        while (System.currentTimeMillis() < until) {
            assertTrue(
                "a finished cycle must not hide an in-flight one",
                repository.refreshing.value,
            )
            Thread.sleep(10)
        }

        gates[1].countDown()
        first.join()
        second.join()
        assertFalse(repository.refreshing.value)
    }

    private fun fakeSuccess(): ApiClient.Outcome.Success =
        ApiClient.Outcome.Success(
            Summary(
                generatedAt = "2026-12-09T09:00:00Z",
                accounts = listOf(
                    AccountSummary(
                        id = "a1",
                        label = "Ollama Personal",
                        provider = "ollama",
                        latest = Snapshot(
                            fetchedAt = "2026-12-09T09:00:00Z",
                            status = "ok",
                            unit = "PERCENT",
                            remaining = 82.68,
                        ),
                    ),
                ),
            ),
        )
}
