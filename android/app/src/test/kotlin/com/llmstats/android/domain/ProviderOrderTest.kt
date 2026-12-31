package com.llmstats.android.domain

import org.junit.Assert.assertEquals
import org.junit.Test

class ProviderOrderTest {

    @Test
    fun customOrderOverridesFactoryOrder() {
        val present = setOf("ollama", "deepseek", "kimi")
        val custom = listOf("kimi", "deepseek", "ollama")

        assertEquals(
            listOf("kimi", "deepseek", "ollama"),
            ProviderCatalog.sortedProviders(present, custom),
        )
    }

    @Test
    fun emptyCustomOrderUsesFactoryOrder() {
        val present = setOf("kimi", "ollama", "deepseek")

        assertEquals(
            listOf("ollama", "deepseek", "kimi"),
            ProviderCatalog.sortedProviders(present, emptyList()),
        )
    }

    @Test
    fun unknownProvidersSortLast() {
        val present = setOf("ollama", "zzz_provider", "aaa_provider")
        val custom = listOf("ollama")

        assertEquals(
            listOf("ollama", "aaa_provider", "zzz_provider"),
            ProviderCatalog.sortedProviders(present, custom),
        )
    }

    @Test
    fun customOrderProvidersNotPresentAreOmitted() {
        val present = setOf("deepseek", "kimi")
        val custom = listOf("ollama", "kimi", "deepseek")

        assertEquals(
            listOf("kimi", "deepseek"),
            ProviderCatalog.sortedProviders(present, custom),
        )
    }
}
