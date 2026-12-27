package com.ardia.android.browse

import android.content.ContentResolver
import android.content.ContentUris
import android.content.Intent
import android.net.Uri
import android.provider.MediaStore
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import com.ardia.browser.DownloadRules
import com.ardia.mobile.DownloadRecord
import com.ardia.mobile.StoredFile
import com.ardia.mobile.cleanFileName
import com.ardia.mobile.savedFile
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

internal const val MOST_LOOKUPS = 4
internal val lookups = Dispatchers.IO.limitedParallelism(MOST_LOOKUPS)

internal class DownloadOpener(
    private val scope: CoroutineScope,
    private val worker: CoroutineDispatcher,
    private val find: (DownloadRecord, List<DownloadRecord>) -> Intent?,
    private val isShown: () -> Boolean,
    private val open: (Intent) -> Unit,
    private val notice: (String) -> Unit,
) {
    private var waitingFor: String? = null
    private var waiting: Job? = null

    fun tap(record: DownloadRecord, listed: List<DownloadRecord>) {
        if (waiting?.isActive == true && waitingFor == record.id) return
        leave()
        waitingFor = record.id
        waiting = scope.launch {
            val found = withContext(worker) { find(record, listed) }
            if (!isShown()) return@launch
            if (found == null) return@launch notice("This file isn’t in Downloads anymore")
            runCatching { open(found) }.onFailure { notice("No app can open this file") }
        }
    }

    fun leave() {
        waiting?.cancel()
    }
}

@Composable
internal fun rememberDownloadOpener(isShown: () -> Boolean, notice: (String) -> Unit, worker: CoroutineDispatcher = lookups): DownloadOpener {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val opener = remember(context, scope) {
        DownloadOpener(scope, worker, { record, listed -> viewing(context.contentResolver, record, listed) }, isShown, { context.startActivity(it) }, notice)
    }
    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { opener.leave() }
    return opener
}

private fun viewing(resolver: ContentResolver, record: DownloadRecord, listed: List<DownloadRecord>): Intent? {
    val uri = locate(resolver, record, listed) ?: return null
    return Intent(Intent.ACTION_VIEW)
        .setDataAndType(uri, DownloadRules.namingType(record.mimeType) ?: resolver.getType(uri))
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
}

private data class FoundFile(val uri: Uri, val name: String, val addedMs: Long, val bytes: Long?)

private val numbered = Regex("^(.*) \\(\\d+\\)(\\.[^.]*)?$")

private fun locate(resolver: ContentResolver, record: DownloadRecord, listed: List<DownloadRecord>): Uri? = runCatching {
    fun mine(files: List<FoundFile>) = savedFile(record, listed, files.map { StoredFile(it.name, it.addedMs, it.bytes) })?.let { files[it.toInt()].uri }
    mine(savedFiles(resolver, "${MediaStore.MediaColumns.DISPLAY_NAME} = ?", arrayOf(record.fileName)))
        ?: mine(savedFiles(resolver, null, null).filter { it.isCalled(record.fileName) })
}.getOrNull()

private fun FoundFile.isCalled(saved: String): Boolean {
    if (cleanFileName(name) == saved) return true
    val (stem, ending) = numbered.find(name)?.destructured ?: return false
    return cleanFileName(stem + ending).equals(saved, ignoreCase = true)
}

private fun savedFiles(resolver: ContentResolver, selection: String?, arguments: Array<String>?): List<FoundFile> {
    val collection = MediaStore.Downloads.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
    val columns = arrayOf(MediaStore.MediaColumns._ID, MediaStore.MediaColumns.DISPLAY_NAME, MediaStore.MediaColumns.DATE_ADDED, MediaStore.MediaColumns.SIZE)
    return resolver.query(collection, columns, selection, arguments, "${MediaStore.MediaColumns.DATE_ADDED} DESC")?.use { cursor ->
        buildList {
            while (cursor.moveToNext()) {
                add(FoundFile(ContentUris.withAppendedId(collection, cursor.getLong(0)), cursor.getString(1).orEmpty(), cursor.getLong(2) * 1000, if (cursor.isNull(3)) null else cursor.getLong(3)))
            }
        }
    }.orEmpty()
}
