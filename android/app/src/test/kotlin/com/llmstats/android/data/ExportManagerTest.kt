package com.llmstats.android.data

import com.llmstats.android.domain.ThemeMode
import java.io.File
import java.nio.file.Files
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

class ExportManagerTest {

    private fun exportFixture(
        dir: File,
        download: (String) -> ByteArray?,
    ): ExportManager {
        val settings = SettingsStore(File(dir, "settings.json"))
        settings.update { it.copy(serverUrl = "https://stats.example.test") }
        val repository = SummaryRepository(
            cacheFile = File(dir, "cache.json"),
            settings = settings,
            tokens = { "test-token" },
            clientFactory = { _, _ ->
                object : ApiClient("https://ignored", "ignored") {
                    override fun downloadExport(format: String): ByteArray? = download(format)
                }
            },
        )
        return ExportManager(dir, repository)
    }

    @Test
    fun exportUsesServerGeneratedBytesForJson() = runBlocking {
        val dir = Files.createTempDirectory("export").toFile()
        try {
            val requested = mutableListOf<String>()
            val remote = "{\"server\":true}".encodeToByteArray()
            val manager = exportFixture(dir) { format ->
                requested += format
                remote
            }

            val file = manager.exportToJSON()

            assertEquals("json", requested.single())
            assertEquals("{\"server\":true}", file.readText())
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun exportUsesServerGeneratedBytesForCsv() = runBlocking {
        val dir = Files.createTempDirectory("export").toFile()
        try {
            val requested = mutableListOf<String>()
            val remote = "id,label\nacc-1,Work\n".encodeToByteArray()
            val manager = exportFixture(dir) { format ->
                requested += format
                remote
            }

            val file = manager.exportToCSV()

            assertEquals("csv", requested.single())
            assertEquals("id,label\nacc-1,Work\n", file.readText())
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun exportJsonFailsWhenServerDoesNotSupportExport() = runBlocking {
        val dir = Files.createTempDirectory("export").toFile()
        try {
            val manager = exportFixture(dir) { null }

            try {
                manager.exportToJSON()
                fail("expected export to fail without server bytes")
            } catch (error: IllegalStateException) {
                assertTrue(error.message.orEmpty().contains("does not support export"))
            }
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun exportCsvFailsWhenServerDoesNotSupportExport() = runBlocking {
        val dir = Files.createTempDirectory("export").toFile()
        try {
            val manager = exportFixture(dir) { null }

            try {
                manager.exportToCSV()
                fail("expected export to fail without server bytes")
            } catch (error: IllegalStateException) {
                assertTrue(error.message.orEmpty().contains("does not support export"))
            }
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun themeModeIsPersisted() {
        val dir = Files.createTempDirectory("settings").toFile()
        try {
            val file = File(dir, "settings.json")
            val store = SettingsStore(file)
            assertEquals(ThemeMode.SYSTEM, store.current.themeMode)

            store.update { it.copy(themeMode = ThemeMode.DARK) }
            assertEquals(ThemeMode.DARK, SettingsStore(file).current.themeMode)
        } finally {
            dir.deleteRecursively()
        }
    }
}
