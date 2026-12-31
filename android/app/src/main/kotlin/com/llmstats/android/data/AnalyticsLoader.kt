package com.llmstats.android.data

import com.llmstats.android.domain.AnalyticsResponse
import com.llmstats.android.domain.CostIntelligenceResponse
import com.llmstats.android.domain.LocalOllamaStatusResponse
import com.llmstats.android.domain.PlanRecommendationResponse
import com.llmstats.android.domain.PricingHistoryPoint
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * Loads server-aggregated analytics off the main thread.
 *
 * Analytics has no cache: the server materializes daily aggregates, so a fresh
 * request is cheap and always reflects the latest poll cycle.
 */
class AnalyticsLoader(
    private val settings: SettingsStore,
    private val tokens: TokenProvider,
    private val clientFactory: (url: String, token: String) -> ApiClient = ::ApiClient,
) {
    suspend fun load(range: String, tag: String = ""): AnalyticsResponse? = withContext(Dispatchers.IO) {
        val client = clientFactory(settings.current.serverUrl, tokens.load().orEmpty())
        client.analytics(range, tag)
    }

    suspend fun loadLocalOllama(): LocalOllamaStatusResponse? = withContext(Dispatchers.IO) {
        val client = clientFactory(settings.current.serverUrl, tokens.load().orEmpty())
        client.localOllama()
    }

    suspend fun loadCostIntelligence(): CostIntelligenceResponse? = withContext(Dispatchers.IO) {
        val client = clientFactory(settings.current.serverUrl, tokens.load().orEmpty())
        client.costIntelligence()
    }

    suspend fun loadPlanRecommendation(): PlanRecommendationResponse? = withContext(Dispatchers.IO) {
        val client = clientFactory(settings.current.serverUrl, tokens.load().orEmpty())
        client.planRecommendation()
    }

    suspend fun loadPricingHistory(
        provider: String,
        range: String = "90d",
    ): List<PricingHistoryPoint>? = withContext(Dispatchers.IO) {
        val client = clientFactory(settings.current.serverUrl, tokens.load().orEmpty())
        client.pricingHistory(provider, range)
    }

    suspend fun recordPricing(): Boolean = withContext(Dispatchers.IO) {
        val client = clientFactory(settings.current.serverUrl, tokens.load().orEmpty())
        client.recordPricing()
    }
}
