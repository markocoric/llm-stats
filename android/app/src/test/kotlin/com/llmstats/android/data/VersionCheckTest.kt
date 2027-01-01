package com.llmstats.android.data

import kotlinx.serialization.json.Json
import mockwebserver3.MockResponse
import mockwebserver3.MockWebServer
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

/** Server version endpoint and the minimum-version gate. */
class VersionCheckTest {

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

    private fun client() = ApiClient(server.url("/").toString().trimEnd('/'), "test-token")

    private val versionJson = """
        {
          "version": "2.0.0",
          "min_client_version": "2.0.0",
          "features": ["badge_text", "active_alerts", "export"]
        }
    """.trimIndent()

    @Test
    fun decodesServerVersionFromSnakeCasePayload() {
        val decoded = Json { ignoreUnknownKeys = true }
            .decodeFromString(ServerVersion.serializer(), versionJson)

        assertEquals("2.0.0", decoded.version)
        assertEquals("2.0.0", decoded.minClientVersion)
        assertEquals(listOf("badge_text", "active_alerts", "export"), decoded.features)
    }

    @Test
    fun getServerVersionCallsVersionEndpoint() {
        server.enqueue(MockResponse.Builder().code(200).body(versionJson).build())

        val version = client().getServerVersion()

        assertEquals("2.0.0", version?.version)
        assertEquals("/api/v1/version", server.takeRequest().target)
    }

    @Test
    fun getServerVersionReturnsNullOn404AndErrors() {
        server.enqueue(MockResponse.Builder().code(404).body("not found").build())
        assertNull(client().getServerVersion())

        server.enqueue(MockResponse.Builder().code(500).body("boom").build())
        assertNull(client().getServerVersion())

        server.enqueue(MockResponse.Builder().code(200).body("<html>").build())
        assertNull(client().getServerVersion())
    }

    @Test
    fun olderServerVersionBlocksTheApp() {
        val version = ServerVersion(version = "0.9.9", minClientVersion = "0.1.0")

        assertFalse(version.isSupported())
        assertFalse(ServerVersion(version = "0.1.0").isSupported())
        assertFalse(ServerVersion(version = "1.0.0").isSupported())
        assertFalse(ServerVersion(version = "1.0.1").isSupported())
        assertFalse(ServerVersion(version = "1.1.0").isSupported())
        assertFalse(ServerVersion(version = "1.1.1").isSupported())
        assertFalse(ServerVersion(version = "1.1.2").isSupported())
        assertFalse(ServerVersion(version = "1.1.3").isSupported())
    }

    @Test
    fun currentAndNewerServerVersionsAreAllowed() {
        assertTrue(ServerVersion(version = "1.3.0").isSupported())
        assertTrue(ServerVersion(version = "1.3.1").isSupported())
        assertTrue(ServerVersion(version = "10.0.0").isSupported())
    }

    @Test
    fun versionComparisonIsNumericNotLexicographic() {
        assertTrue(compareVersions("10.0.0", "2.0.0") > 0)
        assertTrue(compareVersions("2.10.0", "2.9.9") > 0)
        assertEquals(0, compareVersions("2.0", "2.0.0"))
    }
}
