package com.llmstats.android.data

import android.content.Context
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * Downloads the server-generated export and writes it into the app's cache
 * directory for the caller to copy to a user-chosen destination.
 *
 * The server owns the export document (accounts, snapshots, alert rules and
 * budgets). The access token is never part of the file.
 */
class ExportManager internal constructor(
    private val cacheDir: File,
    private val repository: SummaryRepository,
) {

    constructor(
        context: Context,
        repository: SummaryRepository,
    ) : this(context.cacheDir, repository)

    /** Writes the JSON export into the app's cache directory. */
    suspend fun exportToJSON(): File = export("json")

    /** Writes the CSV export into the app's cache directory. */
    suspend fun exportToCSV(): File = export("csv")

    private suspend fun export(extension: String): File = withContext(Dispatchers.IO) {
        val bytes = repository.downloadExport(extension)
            ?: throw IllegalStateException("Server does not support export")
        writeExport(extension, bytes)
    }

    private fun writeExport(extension: String, bytes: ByteArray): File {
        val file = exportFile(extension)
        file.parentFile?.mkdirs()
        file.writeBytes(bytes)
        return file
    }

    private fun exportFile(extension: String): File =
        File(File(cacheDir, EXPORT_DIR), "llm-stats-export-$extension.$extension")
}

private const val EXPORT_DIR = "exports"
