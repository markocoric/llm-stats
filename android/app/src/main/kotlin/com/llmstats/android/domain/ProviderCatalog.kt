package com.llmstats.android.domain

import com.llmstats.android.R

/**
 * Provider metadata shared by the badge, the status screen and the notification.
 *
 * The order, titles, short codes and accents are kept identical to
 * `ProviderCatalog` (macos) and `PROVIDERS` (server/web/assets/app.js) so a
 * provider never changes name or colour between the three clients.
 */
object ProviderCatalog {

    /** Grouping order in the status screen; unknown providers sort last. */
    val order: List<String> = listOf(
        "ollama",
        "deepseek",
        "qwen_token_plan",
        "kimi",
        "mimo",
        "minimax",
        "zai",
        "kimi_coding",
        "opencode_go",
        "mistral",
        "openai_codex",
        "openrouter",
        "openai",
        "antigravity",
    )

    fun title(provider: String): String = when (provider) {
        "ollama" -> "Ollama"
        "deepseek" -> "DeepSeek"
        "qwen_token_plan" -> "QwenCloud"
        "kimi" -> "Kimi"
        "mimo" -> "Xiaomi MiMo"
        "minimax" -> "MiniMax"
        "zai" -> "Z.ai"
        "kimi_coding" -> "Kimi For Coding"
        "opencode_go" -> "OpenCode Go"
        "mistral" -> "Mistral"
        "openai_codex" -> "OpenAI Codex"
        "openrouter" -> "OpenRouter"
        "openai" -> "OpenAI API"
        "antigravity" -> "Antigravity"
        else -> provider
    }

    /**
     * Compact provider code for the badge. Kept short because the collapsed
     * notification row is width-limited.
     */
    fun shortCode(provider: String): String = when (provider) {
        "ollama" -> "O"
        "deepseek" -> "DS"
        "qwen_token_plan" -> "Q"
        "kimi" -> "K"
        "mimo" -> "M"
        "minimax" -> "MM"
        "zai" -> "Z"
        "kimi_coding" -> "KC"
        "opencode_go" -> "OC"
        "mistral" -> "M"
        "openai_codex" -> "CX"
        "openrouter" -> "OR"
        "openai" -> "OA"
        "antigravity" -> "AG"
        else -> "•"
    }

    /**
     * Provider icon drawable converted from devicons.io (MIT).
     * Returns `null` for unknown providers so callers can fall back to a dot or
     * a short code.
     */
    fun iconRes(provider: String): Int? = when (provider) {
        "ollama" -> R.drawable.ic_ollama
        "deepseek" -> R.drawable.ic_deepseek
        "qwen_token_plan" -> R.drawable.ic_qwen
        "kimi", "kimi_coding" -> R.drawable.ic_kimi
        "mimo" -> R.drawable.ic_xiaomimimo
        "minimax" -> R.drawable.ic_minimax
        "zai" -> R.drawable.ic_zai
        "opencode_go" -> R.drawable.ic_opencode
        "mistral" -> R.drawable.ic_mistral
        "openai", "openai_codex" -> R.drawable.ic_openai
        "openrouter" -> R.drawable.ic_openrouter
        "antigravity" -> R.drawable.ic_antigravity
        else -> null
    }

    /** ARGB accents, matching the dashboard CSS and the SwiftUI palette. */
    fun accent(provider: String): Int = when (provider) {
        "ollama" -> 0xFFF97316.toInt()
        "deepseek" -> 0xFF3B82F6.toInt()
        "qwen_token_plan" -> 0xFFA855F7.toInt()
        "kimi" -> 0xFF6366F1.toInt()
        "mimo" -> 0xFF0D9488.toInt()
        "minimax" -> 0xFFDB2777.toInt()
        "zai" -> 0xFF16A34A.toInt()
        "kimi_coding" -> 0xFF4F46E5.toInt()
        "opencode_go" -> 0xFFF43F5E.toInt()
        "mistral" -> 0xFFFF8205.toInt()
        "openai_codex" -> 0xFF10A37F.toInt()
        "openrouter" -> 0xFF7C3AED.toInt()
        "openai" -> 0xFF059669.toInt()
        "antigravity" -> 0xFF2563EB.toInt()
        else -> 0xFF64748B.toInt()
    }

    /**
     * Display ordering: the user's custom order (when non-empty) or [order],
     * with unknown providers sorted last.
     */
    fun sortedProviders(
        present: Collection<String>,
        customOrder: List<String> = emptyList(),
    ): List<String> {
        val effectiveOrder = if (customOrder.isNotEmpty()) customOrder else order
        val known = effectiveOrder.filter { present.contains(it) }
        val rest = present.filterNot { effectiveOrder.contains(it) }.sorted()
        return known + rest
    }
}
