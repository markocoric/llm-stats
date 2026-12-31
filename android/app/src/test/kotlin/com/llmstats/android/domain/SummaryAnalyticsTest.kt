package com.llmstats.android.domain

import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Decoding of the server's cross-provider 24h spend fields.
 *
 * Older servers omit both fields entirely, so they must default to `null` and
 * an empty list rather than failing the whole summary decode.
 */
class SummaryAnalyticsTest {

    private val json = Json { ignoreUnknownKeys = true }

    @Test
    fun decodesTotalAndProviderUsage() {
        val summary = json.decodeFromString<Summary>(
            """
            {
              "generated_at": "2026-12-09T09:00:00Z",
              "totals_by_currency": {},
              "has_warnings": false,
              "accounts": [],
              "total_usage_24h_usd": 12.5,
              "provider_usage_24h": [
                {"provider": "deepseek", "usage_usd": 10.0},
                {"provider": "ollama", "usage_usd": 2.5}
              ]
            }
            """.trimIndent(),
        )

        assertEquals(12.5, summary.totalUsage24hUsd!!, 0.0001)
        assertEquals(2, summary.providerUsage24h.size)
        assertEquals("deepseek", summary.providerUsage24h[0].provider)
        assertEquals(10.0, summary.providerUsage24h[0].usageUsd, 0.0001)
        assertEquals("ollama", summary.providerUsage24h[1].provider)
        assertEquals(2.5, summary.providerUsage24h[1].usageUsd, 0.0001)
    }

    @Test
    fun missingAnalyticsFieldsDefaultGracefully() {
        val summary = json.decodeFromString<Summary>(
            """
            {
              "generated_at": "2026-12-09T09:00:00Z",
              "accounts": []
            }
            """.trimIndent(),
        )

        assertNull(summary.totalUsage24hUsd)
        assertTrue(summary.providerUsage24h.isEmpty())
    }
}
