package com.llmstats.android.data

import com.llmstats.android.domain.AccountSummary
import com.llmstats.android.domain.AlertRule
import com.llmstats.android.domain.AlertType
import com.llmstats.android.domain.BudgetConfig
import com.llmstats.android.domain.Snapshot
import com.llmstats.android.domain.Summary
import com.llmstats.android.domain.ThemeMode
import java.io.File
import java.nio.file.Files
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ExportManagerTest {

    private val summary = Summary(
        generatedAt = "2026-12-30T10:00:00Z",
        accounts = listOf(
            AccountSummary(
                id = "acc-1",
                label = "Work, primary",
                provider = "openai",
                enabled = true,
                latest = Snapshot(
                    fetchedAt = "2026-12-30T09:55:00Z",
                    status = "ok",
                    unit = "USD",
                    remaining = 12.5,
                    limitTotal = 50.0,
                    used = 37.5,
                ),
            ),
        ),
    )

    private val settings = SettingsStore.Settings(
        alertRules = listOf(
            AlertRule(
                id = "rule-1",
                accountId = "acc-1",
                type = AlertType.PERCENT_THRESHOLD,
                threshold = 25.0,
                enabled = true,
                lastTriggeredAt = 1234L,
            ),
        ),
        budgets = listOf(
            BudgetConfig(id = "budget-1", provider = "openai", amount = 50.0, currency = "USD"),
        ),
    )

    @Test
    fun documentContainsAccountsSnapshotsRulesAndBudgets() {
        val document = buildDocument(summary, settings, "2026-12-30T10:00:00Z")

        assertEquals("2026-12-30T10:00:00Z", document.exportedAt)
        assertEquals(1, document.accounts.size)
        val account = document.accounts.single()
        assertEquals("acc-1", account.id)
        assertEquals("Work, primary", account.label)
        assertEquals("openai", account.provider)
        assertTrue(account.enabled)
        val latest = account.latest!!
        assertEquals("2026-12-30T09:55:00Z", latest.fetchedAt)
        assertEquals(12.5, latest.remaining!!, 0.0)
        assertEquals(50.0, latest.limitTotal!!, 0.0)
        assertEquals(37.5, latest.used!!, 0.0)
        assertEquals(1, document.alertRules.size)
        assertEquals(1, document.budgets.size)
    }

    @Test
    fun jsonRoundTripsThroughSerialization() {
        val document = buildDocument(summary, settings, "2026-12-30T10:00:00Z")
        val json = Json { prettyPrint = true; encodeDefaults = true }
        val encoded = json.encodeToString(ExportDocument.serializer(), document)
        val decoded = json.decodeFromString(ExportDocument.serializer(), encoded)

        assertEquals(document, decoded)
        assertTrue(encoded.contains("\"exported_at\""))
        assertTrue(encoded.contains("\"alert_rules\""))
        assertTrue(encoded.contains("\"limit_total\""))
    }

    @Test
    fun csvEscapesSpecialCharactersAndIncludesAllSections() {
        val csv = encodeCsv(buildDocument(summary, settings, "2026-12-30T10:00:00Z"))

        assertTrue(csv.contains("# Accounts"))
        assertTrue(csv.contains("\"Work, primary\",openai,true"))
        assertTrue(csv.contains("# Latest snapshots"))
        assertTrue(csv.contains("acc-1,2026-12-30T09:55:00Z,ok,USD,12.5,50.0,37.5"))
        assertTrue(csv.contains("# Alert rules"))
        assertTrue(csv.contains("rule-1,acc-1,PERCENT_THRESHOLD,25.0,true,1234"))
        assertTrue(csv.contains("# Budgets"))
        assertTrue(csv.contains("budget-1,openai,50.0,USD"))
    }

    private fun exportFixture(
        dir: File,
        download: (String) -> ByteArray?,
    ): Pair<ExportManager, SummaryRepository> {
        val settings = SettingsStore(File(dir, "settings.json"))
        settings.update {
            it.copy(
                serverUrl = "https://stats.example.test",
                alertRules = this.settings.alertRules,
                budgets = this.settings.budgets,
            )
        }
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
        return ExportManager(dir, settings, repository) to repository
    }

    @Test
    fun exportUsesServerGeneratedBytesWhenAvailable() = runBlocking {
        val dir = Files.createTempDirectory("export").toFile()
        try {
            val requested = mutableListOf<String>()
            val remote = "{\"server\":true}".encodeToByteArray()
            val (manager, _) = exportFixture(dir) { format ->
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
    fun exportFallsBackToLocalJsonWhenServerReturnsNotFound() = runBlocking {
        val dir = Files.createTempDirectory("export").toFile()
        try {
            val requested = mutableListOf<String>()
            val (manager, _) = exportFixture(dir) { format ->
                requested += format
                null
            }

            val file = manager.exportToJSON()
            val content = file.readText()

            assertEquals("json", requested.single())
            assertTrue(content.contains("\"exported_at\""))
            assertTrue(content.contains("\"alert_rules\""))
            assertTrue(content.contains("budget-1"))
            assertTrue(content.contains("rule-1"))
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun exportFallsBackToLocalCsvWhenServerReturnsNotFound() = runBlocking {
        val dir = Files.createTempDirectory("export").toFile()
        try {
            val requested = mutableListOf<String>()
            val (manager, _) = exportFixture(dir) { format ->
                requested += format
                null
            }

            val file = manager.exportToCSV()
            val content = file.readText()

            assertEquals("csv", requested.single())
            assertTrue(content.contains("# Accounts"))
            assertTrue(content.contains("# Latest snapshots"))
            assertTrue(content.contains("# Alert rules"))
            assertTrue(content.contains("# Budgets"))
            assertTrue(content.contains("budget-1,openai,50.0,USD"))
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
