package com.llmstats.android.domain

/**
 * Pure, pixel-free bar description for one model row.
 *
 * [fractionOfMax] drives the bar height relative to the largest model in the
 * breakdown, while [sharePercent] is the model's share of the combined usage so
 * the list can show proportions without another pass over the data.
 */
data class ModelBreakdownItem(
    val modelName: String,
    val usage: Double,
    val unit: String,
    val fractionOfMax: Float,
    val sharePercent: Double,
)

/**
 * Prepares provider model usage for display, or returns an empty list when no
 * usable breakdown exists (which is the fallback for providers that do not
 * report per-model data).
 *
 * Non-finite and negative values are dropped, blank names are ignored, and rows
 * are ordered from most to least used. Bars are normalized to the largest
 * usage rather than the sum so a low-usage provider still renders readable
 * heights.
 */
fun List<ModelUsage>.toModelBreakdown(): List<ModelBreakdownItem> {
    val usable = filter { entry ->
        entry.modelName.isNotBlank() && entry.usage.isFinite() && entry.usage >= 0.0
    }
    val max = usable.maxOfOrNull { it.usage }?.takeIf { it > 0.0 } ?: return emptyList()
    val total = usable.sumOf { it.usage }
    return usable
        .sortedByDescending { it.usage }
        .map { entry ->
            ModelBreakdownItem(
                modelName = entry.modelName,
                usage = entry.usage,
                unit = entry.unit,
                fractionOfMax = (entry.usage / max).toFloat().coerceIn(0f, 1f),
                sharePercent = if (total > 0.0) entry.usage / total * 100.0 else 0.0,
            )
        }
}
