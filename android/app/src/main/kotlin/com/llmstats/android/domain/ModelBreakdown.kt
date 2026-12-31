package com.llmstats.android.domain

/**
 * Pure, pixel-free bar description for one model row.
 *
 * [fractionOfMax] drives the bar height relative to the largest model in the
 * breakdown, while [sharePercent] is the model's share of the combined usage so
 * the list can show proportions without another pass over the data.
 */
data class ModelBreakdownBar(
    val modelName: String,
    val usage: Double,
    val unit: String,
    val fractionOfMax: Float,
    val sharePercent: Double,
)

/**
 * Prepares the server-computed breakdown for display.
 *
 * The server already filtered, sorted and calculated shares, so this only adds
 * the normalized bar height the canvas needs. Non-finite and non-positive rows
 * are dropped defensively.
 */
@JvmName("serverModelBreakdown")
fun List<ModelBreakdownItem>.toModelBreakdown(): List<ModelBreakdownBar> {
    val usable = filter { entry ->
        entry.modelName.isNotBlank() && entry.usage.isFinite() && entry.usage > 0.0
    }
    val max = usable.maxOfOrNull { it.usage } ?: return emptyList()
    return usable.map { entry ->
        ModelBreakdownBar(
            modelName = entry.modelName,
            usage = entry.usage,
            unit = entry.unit,
            fractionOfMax = (entry.usage / max).toFloat().coerceIn(0f, 1f),
            sharePercent = entry.sharePercentage.takeIf { it.isFinite() } ?: 0.0,
        )
    }
}

/** Uses the server-computed breakdown from the snapshot. */
fun Snapshot.toModelBreakdown(): List<ModelBreakdownBar> =
    modelBreakdown.toModelBreakdown()
