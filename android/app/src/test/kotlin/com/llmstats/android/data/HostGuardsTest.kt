package com.llmstats.android.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Cleartext-target guards shared by the server API client and the local
 * Ollama poller.
 */
class HostGuardsTest {

    // ---------------------------------------------------------------------
    // isLocalHost
    // ---------------------------------------------------------------------

    @Test
    fun `accepts loopback private and link-local hosts`() {
        for (host in listOf(
            "localhost",
            "127.0.0.1",
            "10.0.0.5",
            "172.16.4.2",
            "172.31.255.255",
            "192.168.1.50",
            "169.254.7.7",
            "::1",
            "fe80::1",
            "fd12::abcd",
            "nas.local",
            "something.localhost",
        )) {
            assertTrue("expected $host to be local", isLocalHost(host))
        }
    }

    @Test
    fun `rejects public hosts`() {
        for (host in listOf(
            "example.com",
            "8.8.8.8",
            "172.32.0.1",
            "172.15.0.1",
            "192.169.1.1",
            "170.254.1.1",
            "2001:db8::42",
            "",
        )) {
            assertFalse("expected $host to be non-local", isLocalHost(host))
        }
    }

    // ---------------------------------------------------------------------
    // LocalOllamaSync.normalizeAddress
    // ---------------------------------------------------------------------

    @Test
    fun `normalizes bare LAN addresses to http`() {
        assertEquals(
            "http://192.168.1.50:11434",
            LocalOllamaSync.normalizeAddress("192.168.1.50:11434"),
        )
        assertEquals(
            "http://127.0.0.1:11434",
            LocalOllamaSync.normalizeAddress("127.0.0.1:11434"),
        )
    }

    @Test
    fun `keeps explicit local schemes and trims trailing slashes`() {
        assertEquals(
            "https://nas.local:11434",
            LocalOllamaSync.normalizeAddress("https://nas.local:11434/"),
        )
        assertEquals(
            "http://10.0.0.5:11434",
            LocalOllamaSync.normalizeAddress("http://10.0.0.5:11434/"),
        )
    }

    @Test
    fun `rejects empty addresses`() {
        assertNull(LocalOllamaSync.normalizeAddress(""))
        assertNull(LocalOllamaSync.normalizeAddress("   "))
    }

    @Test
    fun `rejects cleartext to public hosts`() {
        // The LAN poller carries no credentials, but the release manifest
        // permits cleartext process-wide; this guard keeps the flow pointed
        // at the LAN only.
        assertNull(LocalOllamaSync.normalizeAddress("http://example.com:11434"))
        assertNull(LocalOllamaSync.normalizeAddress("203.0.113.7:11434"))
    }

    @Test
    fun `allows https to any host`() {
        assertEquals(
            "https://ollama.example.com",
            LocalOllamaSync.normalizeAddress("https://ollama.example.com"),
        )
    }
}
