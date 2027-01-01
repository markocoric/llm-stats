package com.llmstats.android.data

/**
 * True for hosts where cleartext HTTP is acceptable because no credential is
 * exposed beyond the local network segment: loopback, private (RFC 1918) and
 * link-local IPv4, IPv6 loopback/ULA/link-local, and `.local`/`.localhost`
 * names.
 *
 * Shared by [ApiClient] (bearer-token server calls are upgraded to HTTPS for
 * every other host) and [LocalOllamaSync] (the token-less LAN poller refuses
 * cleartext to non-local hosts), so the two flows cannot drift apart.
 */
internal fun isLocalHost(host: String): Boolean {
    val normalized = host.trim().trim('[', ']').lowercase()
    if (normalized == "localhost" ||
        normalized.endsWith(".localhost") ||
        normalized.endsWith(".local")
    ) {
        return true
    }
    if (normalized == "::1" ||
        normalized.startsWith("fe8") || normalized.startsWith("fe9") ||
        normalized.startsWith("fea") || normalized.startsWith("feb") ||
        normalized.startsWith("fc") || normalized.startsWith("fd")
    ) {
        return true
    }
    val octets = normalized.split('.')
    if (octets.size == 4) {
        val values = octets.map { it.toIntOrNull() ?: return false }
        if (values.any { it < 0 || it > 255 }) return false
        val first = values[0]
        val second = values[1]
        return first == 127 ||
            first == 10 ||
            (first == 172 && second in 16..31) ||
            (first == 192 && second == 168) ||
            (first == 169 && second == 254)
    }
    return false
}
