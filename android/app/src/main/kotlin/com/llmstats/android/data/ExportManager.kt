package com.llmstats.android.data

import android.content.Context
import com.llmstats.android.domain.AlertRule
import com.llmstats.android.domain.BudgetConfig
import com.llmstats.android.domain.Snapshot
import com.llmstats.android.domain.Summary
import java.io.File
import java.time.Instant
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json

/**
 * Builds a portable snapshot of everything this device knows: the accounts and
 * their latest quota numbers, plus the alert rules and budgets.
 *
 * Newer servers generate the file (`GET /api/v1/export`) so alert rules and
 * budgets stored on the server are included and the device only saves the
 * bytes. If the server is older (404) or unreachable, the local generator below
 * builds the same document from the cached summary and [SettingsStore].
 *
 * The server token is deliberately excluded — an export is meant to be shared or
 * opened in a spreadsheet, and credentials must never leave the Keystore.
 */
class ExportManager internal constructor(
    private val cacheDir: File,
    private val settings: SettingsStore,
    private val repository: SummaryRepository,
    private val json: Json = Json { prettyPrint = true; encodeDefaults = true },
) {

    constructor(
        context: Context,
        settings: SettingsStore,
        repository: SummaryRepository,
        json: Json = Json { prettyPrint = true; encodeDefaults = true },
    ) : this(context.cacheDir, settings, repository, json)

    /**
     * Writes the export as pretty-printed JSON into the app's cache directory.
     * Prefers the server-generated file and falls back to local generation.
     * Callers copy the returned file to a user-chosen destination.
     */
    suspend fun exportToJSON(): File = withContext(Dispatchers.IO) {
        val remote = repository.downloadExport("json")
        if (remote != null) {
            writeExport("json", remote)
        } else {
            exportLocalJSON()
        }
    }

    /** Writes the export as sectioned CSV into the app's cache directory. */
    suspend fun exportToCSV(): File = withContext(Dispatchers.IO) {
        val remote = repository.downloadExport("csv")
        if (remote != null) {
            writeExport("csv", remote)
        } else {
            exportLocalCSV()
        }
    }

    private fun exportLocalJSON(): File {
        val document = document()
        return writeExport(
            "json",
            json.encodeToString(ExportDocument.serializer(), document).encodeToByteArray(),
        )
    }

    private fun exportLocalCSV(): File = writeExport("csv", encodeCsv(document()).encodeToByteArray())

    private fun writeExport(extension: String, bytes: ByteArray): File {
        val file = exportFile(extension)
        file.parentFile?.mkdirs()
        file.writeBytes(bytes)
        return file
    }

    private fun exportFile(extension: String): File =
        File(File(cacheDir, EXPORT_DIR), "llm-stats-export-$extension.$extension")

    private fun document(): ExportDocument = buildDocument(
        summary = repository.current.summaryOrNull,
        settings = settings.current,
        exportedAt = Instant.now().toString(),
    )
}

/** Flattened export model; field names mirror the server contract where they exist. */
@Serializable
data class ExportDocument(
    @SerialName("exported_at") val exportedAt: String,
    val accounts: List<ExportAccount> = emptyList(),
    @SerialName("alert_rules") val alertRules: List<AlertRule> = emptyList(),
    val budgets: List<BudgetConfig> = emptyList(),
)

@Serializable
data class ExportAccount(
    val id: String,
    val label: String,
    val provider: String,
    val enabled: Boolean,
    val latest: ExportSnapshot? = null,
)

@Serializable
data class ExportSnapshot(
    @SerialName("fetched_at") val fetchedAt: String,
    val status: String,
    val unit: String,
    val remaining: Double?,
    @SerialName("limit_total") val limitTotal: Double?,
    val used: Double?,
)

/**
 * Flattens the in-memory summary and settings into [ExportDocument]. Kept pure
 * so the shaping logic can be tested without an Android Context.
 */
fun buildDocument(
    summary: Summary?,
    settings: SettingsStore.Settings,
    exportedAt: String,
): ExportDocument = ExportDocument(
    exportedAt = exportedAt,
    accounts = summary?.accounts.orEmpty().map { account ->
        ExportAccount(
            id = account.id,
            label = account.label,
            provider = account.provider,
            enabled = account.enabled,
            latest = account.latest?.toExportSnapshot(),
        )
    },
    alertRules = settings.alertRules,
    budgets = settings.budgets,
)

private fun Snapshot.toExportSnapshot(): ExportSnapshot = ExportSnapshot(
    fetchedAt = fetchedAt,
    status = status,
    unit = unit,
    remaining = remaining,
    limitTotal = limitTotal,
    used = used,
)

/**
 * Sectioned CSV: one header + rows per dataset, separated by a blank line, so a
 * spreadsheet opens it as a readable sheet instead of one mixed table.
 */
fun encodeCsv(document: ExportDocument): String = buildString {
    appendLine("# Accounts")
    appendLine(csvRow("id", "label", "provider", "enabled"))
    for (account in document.accounts) {
        appendLine(csvRow(account.id, account.label, account.provider, account.enabled.toString()))
    }

    appendLine()
    appendLine("# Latest snapshots")
    appendLine(
        csvRow(
            "account_id",
            "fetched_at",
            "status",
            "unit",
            "remaining",
            "limit_total",
            "used",
        ),
    )
    for (account in document.accounts) {
        val snapshot = account.latest ?: continue
        appendLine(
            csvRow(
                account.id,
                snapshot.fetchedAt,
                snapshot.status,
                snapshot.unit,
                snapshot.remaining?.toString().orEmpty(),
                snapshot.limitTotal?.toString().orEmpty(),
                snapshot.used?.toString().orEmpty(),
            ),
        )
    }

    appendLine()
    appendLine("# Alert rules")
    appendLine(csvRow("id", "account_id", "type", "threshold", "enabled", "last_triggered_at"))
    for (rule in document.alertRules) {
        appendLine(
            csvRow(
                rule.id,
                rule.accountId,
                rule.type.name,
                rule.threshold.toString(),
                rule.enabled.toString(),
                rule.lastTriggeredAt?.toString().orEmpty(),
            ),
        )
    }

    appendLine()
    appendLine("# Budgets")
    appendLine(csvRow("id", "provider", "amount", "currency"))
    for (budget in document.budgets) {
        appendLine(csvRow(budget.id, budget.provider, budget.amount.toString(), budget.currency))
    }
}

private fun csvRow(vararg cells: String): String = cells.joinToString(",") { csvCell(it) }

private fun csvCell(value: String): String {
    val needsQuoting = value.any { it == ',' || it == '"' || it == '\n' || it == '\r' }
    return if (needsQuoting) "\"${value.replace("\"", "\"\"")}\"" else value
}

private const val EXPORT_DIR = "exports"
