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
    private val find: (DownloadRecord) -> Intent?,
    private val isShown: () -> Boolean,
    private val open: (Intent) -> Unit,
    private val notice: (String) -> Unit,
) {
    private var waitingFor: String? = null
    private var waiting: Job? = null

    fun tap(record: DownloadRecord) {
        if (waiting?.isActive == true && waitingFor == record.id) return
        leave()
        waitingFor = record.id
        waiting = scope.launch {
            val found = withContext(worker) { find(record) }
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
        DownloadOpener(scope, worker, { viewing(context.contentResolver, it) }, isShown, { context.startActivity(it) }, notice)
    }
    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { opener.leave() }
    return opener
}

private fun viewing(resolver: ContentResolver, record: DownloadRecord): Intent? {
    val uri = locate(resolver, record.fileName) ?: return null
    return Intent(Intent.ACTION_VIEW)
        .setDataAndType(uri, DownloadRules.namingType(record.mimeType) ?: resolver.getType(uri))
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
}

private fun locate(resolver: ContentResolver, fileName: String): Uri? {
    val collection = MediaStore.Downloads.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
    return runCatching {
        resolver.query(
            collection,
            arrayOf(MediaStore.MediaColumns._ID),
            "${MediaStore.MediaColumns.DISPLAY_NAME} = ?",
            arrayOf(fileName),
            "${MediaStore.MediaColumns.DATE_ADDED} DESC",
        )?.use { cursor -> if (cursor.moveToFirst()) ContentUris.withAppendedId(collection, cursor.getLong(0)) else null }
    }.getOrNull()
}
