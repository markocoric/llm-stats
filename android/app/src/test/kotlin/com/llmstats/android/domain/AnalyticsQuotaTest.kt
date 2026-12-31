package com.llmstats.android.domain

import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Test

/** Decoding of the per-quota analytics breakdown. */
class AnalyticsQuotaTest {
    private val json = Json { ignoreUnknownKeys = true }

    @Test
    fun decodesQuotaBreakdownFromAnalyticsResponse() {
        val response = json.decodeFromString<AnalyticsResponse>(
            """
            {
              "range": "7d",
              "total_spend_usd": 5.0,
              "provider_breakdown": [
                {
                  "provider": "mistral",
                  "spend_usd": 5.0,
                  "percentage": 100.0,
                  "quotas": [
                    {
                      "quota_type": "api_budget",
                      "quota_label": "API Budget",
                      "usage_usd": 3.0,
                      "usage_tokens": 0
                    },
                    {
                      "quota_type": "vibe_budget",
                      "quota_label": "Vibe Budget",
                      "usage_usd": 2.0,
                      "usage_tokens": 0
                    }
                  ]
                }
              ],
              "provider_usage": [
                {
                  "provider": "mistral",
                  "total_usage_usd": 5.0,
                  "total_usage_tokens": 0,
                  "quotas": [
                    {
                      "quota_type": "api_budget",
                      "quota_label": "API Budget",
                      "usage_usd": 3.0,
                      "usage_tokens": 0
                    }
                  ]
                }
              ]
            }
            """.trimIndent(),
        )

        val quotas = response.providerBreakdown.single().quotas
        assertEquals(2, quotas.size)
        assertEquals("api_budget", quotas[0].quotaType)
        assertEquals("API Budget", quotas[0].quotaLabel)
        assertEquals(3.0, quotas[0].usageUsd, 0.0001)
        assertEquals("vibe_budget", quotas[1].quotaType)
        assertEquals(5.0, response.providerUsage.single().totalUsageUsd, 0.0001)
    }

    @Test
    fun olderAnalyticsPayloadDefaultsQuotasToEmpty() {
        val response = json.decodeFromString<AnalyticsResponse>(
            """
            {
              "range": "7d",
              "total_spend_usd": 1.0,
              "provider_breakdown": [
                {"provider": "deepseek", "spend_usd": 1.0, "percentage": 100.0}
              ]
            }
            """.trimIndent(),
        )

        assertEquals(0, response.providerBreakdown.single().quotas.size)
        assertEquals(0, response.providerUsage.size)
    }
}
