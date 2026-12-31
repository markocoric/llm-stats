package com.llmstats.android.domain

import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Parsing and display preparation for the per-model usage breakdown.
 *
 * The server derives the breakdown from provider payloads and sends it as
 * `model_usage` on the snapshot; providers without per-model data simply omit
 * it, which must decode to an empty list rather than failing the summary.
 */
class ModelBreakdownTest {

    private val json = Json { ignoreUnknownKeys = true }

    @Test
    fun decodesModelUsageFromSnapshot() {
        val snapshot = json.decodeFromString<Snapshot>(
            """
            {
              "status": "ok",
              "unit": "PERCENT",
              "model_usage": [
                {"model_name": "MiniMax-M2.7", "usage": 93.5, "unit": "PERCENT"},
                {"model_name": "MiniMax-M1", "usage": 60.0, "unit": "PERCENT"}
              ]
            }
            """.trimIndent(),
        )

        assertEquals(2, snapshot.modelUsage.size)
        assertEquals("MiniMax-M2.7", snapshot.modelUsage[0].modelName)
        assertEquals(93.5, snapshot.modelUsage[0].usage, 0.0001)
        assertEquals("PERCENT", snapshot.modelUsage[0].unit)
    }

    @Test
    fun missingModelUsageDefaultsToEmptyList() {
        val snapshot = json.decodeFromString<Snapshot>(
            """{"status": "ok", "unit": "USD", "remaining": 10.0}""",
        )
        assertTrue(snapshot.modelUsage.isEmpty())
    }

    @Test
    fun decodesServerModelBreakdownFromSnapshot() {
        val snapshot = json.decodeFromString<Snapshot>(
            """
            {
              "status": "ok",
              "unit": "PERCENT",
              "model_breakdown": [
                {
                  "model_name": "MiniMax-M2.7",
                  "usage": 80.0,
                  "unit": "PERCENT",
                  "share_percentage": 80.0
                },
                {
                  "model_name": "MiniMax-M1",
                  "usage": 20.0,
                  "unit": "PERCENT",
                  "share_percentage": 20.0
                }
              ]
            }
            """.trimIndent(),
        )

        val breakdown = snapshot.toModelBreakdown()
        assertEquals(2, breakdown.size)
        assertEquals("MiniMax-M2.7", breakdown[0].modelName)
        assertEquals(80.0, breakdown[0].sharePercent, 0.0001)
        assertEquals(1f, breakdown[0].fractionOfMax, 0.0001f)
    }

    @Test
    fun usesServerBreakdownWhenPresent() {
        val snapshot = json.decodeFromString<Snapshot>(
            """
            {
              "status": "ok",
              "unit": "PERCENT",
              "model_usage": [
                {"model_name": "local-model", "usage": 10.0, "unit": "PERCENT"}
              ],
              "model_breakdown": [
                {
                  "model_name": "server-model",
                  "usage": 75.0,
                  "unit": "PERCENT",
                  "share_percentage": 75.0
                }
              ]
            }
            """.trimIndent(),
        )

        val breakdown = snapshot.toModelBreakdown()
        assertEquals(1, breakdown.size)
        assertEquals("server-model", breakdown[0].modelName)
        assertEquals(75.0, breakdown[0].sharePercent, 0.0001)
    }

    @Test
    fun emptyServerBreakdownDoesNotUseLocalModelUsage() {
        val snapshot = json.decodeFromString<Snapshot>(
            """
            {
              "status": "ok",
              "unit": "PERCENT",
              "model_usage": [
                {"model_name": "MiniMax-M1", "usage": 20.0, "unit": "PERCENT"},
                {"model_name": "MiniMax-M2.7", "usage": 80.0, "unit": "PERCENT"}
              ],
              "model_breakdown": []
            }
            """.trimIndent(),
        )

        val breakdown = snapshot.toModelBreakdown()
        assertTrue(breakdown.isEmpty())
    }
}
