package com.llmstats.android.data

/**
 * The credential the repository needs, as an interface.
 *
 * This exists so cache behaviour is testable without an Android
 * [android.content.Context]: [TokenStore] is the only production implementation,
 * and a test can pass a lambda.
 */
fun interface TokenProvider {
    fun load(): String?
}
