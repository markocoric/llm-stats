package com.llmstats.android.domain

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Geometry behind the history chart, kept pure so it runs on the JVM.
 *
 * The contract is parity with `renderHistory` in the web dashboard: successful
 * snapshots only, a fixed `0..100` PERCENT axis, a 6% grace for currency, and
 * `spanGaps: false` (a failed snapshot keeps its x-slot but breaks the line).
 */
class HistoryChartDataTest {

    private fun point(
        at: String,
        status: String = "ok",
        unit: String = "USD",
        remaining: Double? = 1.0,
        used: Double? = null,
        limitTotal: Double? = null,
    ) = Snapshot(
        fetchedAt = at,
        status = status,
        unit = unit,
        remaining = remaining,
        used = used,
        limitTotal = limitTotal,
    )

    private fun response(
        vararg points: Snapshot,
        analytics: UsageAnalytics? = null,
    ) = HistoryResponse(
        accountId = "a1",
        range = "7d",
        points = points.toList(),
        usageAnalytics = analytics,
    )

    private fun analytics(
        totalUsed: Double,
        avgDailyUsage: Double,
        daysUntilExhaustion: Double?,
        unit: String,
    ) = UsageAnalytics(
        totalUsed = totalUsed,
        avgDailyUsage = avgDailyUsage,
        daysUntilExhaustion = daysUntilExhaustion,
        unit = unit,
    )

    @Test
    fun emptyResponseHasNothingToPlot() {
        assertNull(response().toChartData())
    }

    @Test
    fun onlyFailedOrValuelessSnapshotsIsEmpty() {
        val chart = response(
            point("2026-12-09T07:00:00Z", status = "error", remaining = null),
            point("2026-12-09T08:00:00Z", status = "ok", remaining = null),
            point("2026-12-09T09:00:00Z", status = "ok", remaining = Double.NaN),
        ).toChartData()
        assertNull("an unusable reading must not produce a chart", chart)
    }

    @Test
    fun percentAxisIsPinnedToZeroAndHundred() {
        val chart = response(
            point("2026-12-09T07:00:00Z", unit = "PERCENT", remaining = 25.0),
            point("2026-12-09T08:00:00Z", unit = "PERCENT", remaining = 75.0),
        ).toChartData()!!

        assertEquals(0.0, chart.minY, 0.0001)
        assertEquals(100.0, chart.maxY, 0.0001)
        assertEquals(0.25f, chart.points[0].y, 0.0001f)
        assertEquals(0.75f, chart.points[1].y, 0.0001f)
    }

    @Test
    fun currencyAxisUsesSixPercentGrace() {
        val chart = response(
            point("2026-12-09T07:00:00Z", unit = "USD", remaining = 10.0),
            point("2026-12-09T08:00:00Z", unit = "USD", remaining = 20.0),
        ).toChartData()!!

        assertEquals(9.4, chart.minY, 0.0001)
        assertEquals(20.6, chart.maxY, 0.0001)
        // Both real values land strictly inside the padded axis.
        assertTrue(chart.points[0].y > 0f && chart.points[0].y < 0.5f)
        assertTrue(chart.points[1].y > 0.5f && chart.points[1].y < 1f)
    }

    @Test
    fun constantValuesStillGetAUsableRange() {
        val chart = response(
            point("2026-12-09T07:00:00Z", unit = "USD", remaining = 5.0),
            point("2026-12-09T08:00:00Z", unit = "USD", remaining = 5.0),
        ).toChartData()!!
        assertTrue(chart.maxY > chart.minY)
        assertEquals(0.5f, chart.points[0].y, 0.0001f)
    }

    @Test
    fun gapKeepsItsSlotButBreaksTheLine() {
        val chart = response(
            point("2026-12-09T07:00:00Z", unit = "USD", remaining = 5.0),
            point("2026-12-09T08:00:00Z", status = "error", unit = "USD", remaining = null),
            point("2026-12-09T09:00:00Z", unit = "USD", remaining = 3.0),
        ).toChartData()!!

        assertEquals(3, chart.points.size)
        assertEquals(2, chart.okCount)
        assertNotNull(chart.points[0].remaining)
        assertNull("a failed snapshot must be a gap", chart.points[1].remaining)
        assertNotNull(chart.points[2].remaining)
        assertEquals(0f, chart.points[0].x, 0.0001f)
        assertEquals(0.5f, chart.points[1].x, 0.0001f)
        assertEquals(1f, chart.points[2].x, 0.0001f)
    }

    @Test
    fun singleReadingIsStillDrawable() {
        val chart = response(
            point("2026-12-09T07:00:00Z", unit = "PERCENT", remaining = 50.0),
        ).toChartData()!!
        assertEquals(1, chart.okCount)
        assertEquals(1, chart.points.size)
        assertEquals(0f, chart.points[0].x, 0.0001f)
        assertEquals(0.5f, chart.points[0].y, 0.0001f)
        assertEquals(50.0, chart.latestValue!!, 0.0001)
    }

    @Test
    fun unsortedInputIsOrderedByFetchedAt() {
        val chart = response(
            point("2026-12-09T09:00:00Z", unit = "USD", remaining = 3.0),
            point("2026-12-09T07:00:00Z", unit = "USD", remaining = 1.0),
            point("2026-12-09T08:00:00Z", unit = "USD", remaining = 2.0),
        ).toChartData()!!

        assertEquals("2026-12-09T07:00:00Z", chart.firstAt)
        assertEquals("2026-12-09T09:00:00Z", chart.lastAt)
        assertEquals(1.0, chart.points[0].remaining!!, 0.0001)
        assertEquals(3.0, chart.latestValue!!, 0.0001)
    }

    @Test
    fun pointsCarryTheirTimestampForTheTooltip() {
        val chart = response(
            point("2026-12-09T07:00:00Z", unit = "USD", remaining = 1.0),
            point("2026-12-09T08:00:00Z", status = "error", unit = "USD", remaining = null),
            point("2026-12-09T09:00:00Z", unit = "USD", remaining = 3.0),
        ).toChartData()!!

        // A tap readout needs the slot's own date, including onto a gap slot.
        assertEquals("2026-12-09T07:00:00Z", chart.points[0].fetchedAt)
        assertEquals("2026-12-09T08:00:00Z", chart.points[1].fetchedAt)
        assertEquals("2026-12-09T09:00:00Z", chart.points[2].fetchedAt)
    }

    @Test
    fun xIsMonotonicAndNormalized() {
        val chart = response(
            *(0..9).map { index ->
                point(
                    "2026-12-09T%02d:00:00Z".format(index),
                    unit = "USD",
                    remaining = index.toDouble(),
                )
            }.toTypedArray(),
        ).toChartData()!!

        assertEquals(10, chart.points.size)
        assertEquals(0f, chart.points.first().x, 0.0001f)
        assertEquals(1f, chart.points.last().x, 0.0001f)
        for (index in 1 until chart.points.size) {
            assertTrue(chart.points[index].x >= chart.points[index - 1].x)
        }
    }

    @Test
    fun blankUnitFallsBackToUsd() {
        val chart = response(
            point("2026-12-09T07:00:00Z", unit = "  ", remaining = 2.0),
        ).toChartData()!!
        assertEquals("USD", chart.unit)
    }

    @Test
    fun axisValueIsCompactAndReadable() {
        assertEquals("100%", Format.axisValue(100.0, "PERCENT"))
        assertEquals("6.6 USD", Format.axisValue(6.55, "USD"))
        val tokens = Format.axisValue(1_500_000.0, "TOKENS")
        assertTrue("large counts must be abbreviated, got $tokens", tokens.endsWith("M"))
        assertEquals(Format.UNKNOWN, Format.axisValue(Double.NaN, "USD"))
    }

    @Test
    fun vibeChartReadsBudgetFromRawJson() {
        val raw = Json.parseToJsonElement(
            """
            {
              "vibe_budget": {
                "initial_budget": 300.0,
                "usage_percentage": 10.0,
                "windows": [
                  { "amount": 300.0, "used": 45.0 }
                ]
              }
            }
            """.trimIndent(),
        ) as JsonObject
        val chart = response(
            Snapshot(
                fetchedAt = "2026-12-09T07:00:00Z",
                status = "ok",
                unit = "USD",
                remaining = 29.0,
                rawJson = raw,
            ),
        ).toVibeChartData()!!

        assertEquals(1, chart.okCount)
        assertEquals(255.0, chart.latestValue!!, 0.0001)
        assertEquals("USD", chart.unit)
    }

    @Test
    fun vibeChartFallsBackToUsagePercentageWithoutWindowUsed() {
        val raw = Json.parseToJsonElement(
            """{"vibe_budget":{"initial_budget":200.0,"usage_percentage":25.0}}""",
        ) as JsonObject
        val chart = response(
            Snapshot(
                fetchedAt = "2026-12-09T07:00:00Z",
                status = "ok",
                unit = "USD",
                remaining = 1.0,
                rawJson = raw,
            ),
        ).toVibeChartData()!!

        assertEquals(150.0, chart.latestValue!!, 0.0001)
    }

    @Test
    fun vibeChartFallsBackToVibeWindowWhenRawJsonIsAbsent() {
        val chart = response(
            Snapshot(
                fetchedAt = "2026-12-09T07:00:00Z",
                status = "ok",
                unit = "USD",
                remaining = 29.0,
                windows = listOf(
                    QuotaWindow(
                        label = "Vibe Code monthly",
                        unit = "USD",
                        remaining = 250.0,
                    ),
                ),
            ),
        ).toVibeChartData()!!

        assertEquals(250.0, chart.latestValue!!, 0.0001)
    }

    @Test
    fun vibeChartKeepsGapsTimeAlignedWithPrimary() {
        val raw = Json.parseToJsonElement(
            """{"vibe_budget":{"initial_budget":300.0,"windows":[{"used":30.0}]}}""",
        ) as JsonObject
        val chart = response(
            Snapshot(
                fetchedAt = "2026-12-09T07:00:00Z",
                status = "ok",
                unit = "USD",
                remaining = 29.0,
                rawJson = raw,
            ),
            Snapshot(
                fetchedAt = "2026-12-09T08:00:00Z",
                status = "ok",
                unit = "USD",
                remaining = 28.0,
            ),
            Snapshot(
                fetchedAt = "2026-12-09T09:00:00Z",
                status = "ok",
                unit = "USD",
                remaining = 27.0,
                rawJson = raw,
            ),
        ).toVibeChartData()!!

        assertEquals(3, chart.points.size)
        assertEquals(2, chart.okCount)
        assertEquals(0f, chart.points[0].x, 0.0001f)
        assertNull(chart.points[1].remaining)
        assertEquals(1f, chart.points[2].x, 0.0001f)
    }

    @Test
    fun usageChartUsesServerBurnRateAndDaysUntilExhaustion() {
        val usage = response(
            point(
                "2026-12-07T00:00:00Z",
                unit = "USD",
                remaining = 90.0,
                used = 10.0,
                limitTotal = 100.0,
            ),
            point(
                "2026-12-09T00:00:00Z",
                unit = "USD",
                remaining = 86.0,
                used = 14.0,
                limitTotal = 100.0,
            ),
            analytics = analytics(4.0, 2.0, 7.0, "USD"),
        ).toUsageChartData()!!

        assertEquals(2, usage.okCount)
        assertEquals(4.0, usage.totalUsed, 0.0001)
        assertEquals(2.0, usage.avgDailyUsage, 0.0001)
        assertEquals(7.0, usage.daysUntilExhaustion!!, 0.0001)
        assertEquals(14.0, usage.latestValue!!, 0.0001)
        assertEquals(1f, usage.points.last().x, 0.0001f)
    }

    @Test
    fun usageChartWithoutLimitHasNoExhaustionEstimate() {
        val usage = response(
            point("2026-12-07T00:00:00Z", unit = "PERCENT", remaining = 80.0, used = 20.0),
            point("2026-12-09T00:00:00Z", unit = "PERCENT", remaining = 60.0, used = 40.0),
            analytics = analytics(20.0, 10.0, null, "PERCENT"),
        ).toUsageChartData()!!

        assertEquals(20.0, usage.totalUsed, 0.0001)
        assertEquals(10.0, usage.avgDailyUsage, 0.0001)
        assertNull(usage.daysUntilExhaustion)
        assertEquals(0.0, usage.minY, 0.0001)
        assertEquals(100.0, usage.maxY, 0.0001)
    }

    @Test
    fun usageChartWithZeroUsageHasNoBurnRateOrForecast() {
        val usage = response(
            point(
                "2026-12-07T00:00:00Z",
                unit = "USD",
                remaining = 100.0,
                used = 0.0,
                limitTotal = 100.0,
            ),
            point(
                "2026-12-09T00:00:00Z",
                unit = "USD",
                remaining = 100.0,
                used = 0.0,
                limitTotal = 100.0,
            ),
            analytics = analytics(0.0, 0.0, null, "USD"),
        ).toUsageChartData()!!

        assertEquals(0.0, usage.totalUsed, 0.0001)
        assertEquals(0.0, usage.avgDailyUsage, 0.0001)
        assertNull(usage.daysUntilExhaustion)
    }

    @Test
    fun usageChartIgnoresFailedPointsAndEmptyResponses() {
        val usage = response(
            point("2026-12-09T07:00:00Z", unit = "USD", remaining = 5.0, used = 5.0),
            point(
                "2026-12-09T08:00:00Z",
                status = "error",
                unit = "USD",
                remaining = null,
                used = null,
            ),
            point("2026-12-09T09:00:00Z", unit = "USD", remaining = 3.0, used = 7.0),
            analytics = analytics(2.0, 1.0, null, "USD"),
        ).toUsageChartData()!!

        assertEquals(2, usage.okCount)
        assertEquals(3, usage.points.size)
        assertNull("a failed snapshot must be a gap", usage.points[1].remaining)
        assertNull(
            response(analytics = analytics(0.0, 0.0, null, "USD")).toUsageChartData(),
        )
        assertNull(
            response(
                point("2026-12-09T07:00:00Z", used = null),
                analytics = analytics(0.0, 0.0, null, "USD"),
            ).toUsageChartData(),
        )
    }

    @Test
    fun usageChartPrefersServerAnalyticsWhenPresent() {
        val usage = HistoryResponse(
            accountId = "a1",
            range = "7d",
            points = listOf(
                point(
                    "2026-12-07T00:00:00Z",
                    unit = "USD",
                    remaining = 90.0,
                    used = 10.0,
                    limitTotal = 100.0,
                ),
                point(
                    "2026-12-09T00:00:00Z",
                    unit = "USD",
                    remaining = 86.0,
                    used = 14.0,
                    limitTotal = 100.0,
                ),
            ),
            usageAnalytics = UsageAnalytics(
                totalUsed = 9.5,
                avgDailyUsage = 4.75,
                daysUntilExhaustion = 3.0,
                unit = "USD",
            ),
        ).toUsageChartData()!!

        assertEquals(9.5, usage.totalUsed, 0.0001)
        assertEquals(4.75, usage.avgDailyUsage, 0.0001)
        assertEquals(3.0, usage.daysUntilExhaustion!!, 0.0001)
    }

    @Test
    fun usageChartIsNullWhenServerAnalyticsIsMissing() {
        val usage = HistoryResponse(
            accountId = "a1",
            range = "7d",
            points = listOf(
                point(
                    "2026-12-07T00:00:00Z",
                    unit = "USD",
                    remaining = 90.0,
                    used = 10.0,
                    limitTotal = 100.0,
                ),
                point(
                    "2026-12-09T00:00:00Z",
                    unit = "USD",
                    remaining = 86.0,
                    used = 14.0,
                    limitTotal = 100.0,
                ),
            ),
            usageAnalytics = null,
        ).toUsageChartData()

        assertNull(usage)
    }

    @Test
    fun historyResponseDecodesUsageAnalytics() {
        val decoded = Json { ignoreUnknownKeys = true }
            .decodeFromString(
                HistoryResponse.serializer(),
                """
                {
                  "account_id": "a1",
                  "range": "7d",
                  "points": [],
                  "usage_analytics": {
                    "total_used": 4.0,
                    "avg_daily_usage": 2.0,
                    "days_until_exhaustion": 7.0,
                    "unit": "USD"
                  }
                }
                """,
            )

        assertEquals(
            UsageAnalytics(
                totalUsed = 4.0,
                avgDailyUsage = 2.0,
                daysUntilExhaustion = 7.0,
                unit = "USD",
            ),
            decoded.usageAnalytics,
        )
    }

    @Test
    fun rateAndDaysRemainingFormatting() {
        assertEquals("$0.42/day", Format.rate(0.42, "USD"))
        assertEquals("1.5%/day", Format.rate(1.5, "PERCENT"))
        assertEquals(Format.UNKNOWN, Format.rate(Double.NaN, "USD"))
        assertEquals("~12 days", Format.daysRemaining(12.0))
        assertEquals("~1 day", Format.daysRemaining(1.0))
        assertEquals("<1 day", Format.daysRemaining(0.4))
        assertEquals(">30 days", Format.daysRemaining(31.0))
    }

    @Test
    fun vibeChartIsNullForProvidersWithoutVibeBudget() {
        assertNull(
            response(
                point("2026-12-09T07:00:00Z", unit = "USD", remaining = 10.0),
                point("2026-12-09T08:00:00Z", unit = "USD", remaining = 9.0),
            ).toVibeChartData(),
        )
    }
}
