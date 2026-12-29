package com.ardia.browser

import android.content.ContentProvider
import android.content.ContentUris
import android.content.ContentValues
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.provider.MediaStore
import java.io.File
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class DownloadedNameTest {
    internal class RenamingMedia : ContentProvider() {
        var name: String? = null
        var renamesTo: String? = null
        var answers = true

        override fun onCreate() = true

        override fun insert(uri: Uri, values: ContentValues?): Uri {
            name = values?.getAsString(MediaStore.MediaColumns.DISPLAY_NAME)
            return ContentUris.withAppendedId(uri, 1L)
        }

        override fun query(uri: Uri, projection: Array<out String>?, selection: String?, selectionArgs: Array<out String>?, sortOrder: String?): Cursor {
            if (!answers) error("storage is busy")
            return MatrixCursor(projection!!).apply { if (selection == null) name?.let { addRow(arrayOf(it)) } }
        }

        override fun update(uri: Uri, values: ContentValues?, selection: String?, selectionArgs: Array<out String>?): Int {
            renamesTo?.let { name = it } ?: run { answers = false }
            return 1
        }

        override fun delete(uri: Uri, selection: String?, selectionArgs: Array<out String>?) = 1

        override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor =
            ParcelFileDescriptor.open(File.createTempFile("download", null, context!!.cacheDir), ParcelFileDescriptor.MODE_READ_WRITE)

        override fun getType(uri: Uri): String? = null
    }

    private fun savedAs(renamesTo: String?): String = saved(renamesTo).fileName

    private fun saved(renamesTo: String?, headers: Map<String, List<String>> = mapOf("content-length" to listOf("5")), announced: Long = 5): DownloadOutcome.Finished {
        val media = Robolectric.buildContentProvider(RenamingMedia::class.java).create("media").get()
        media.renamesTo = renamesTo
        val downloads = SystemDownloads(RuntimeEnvironment.getApplication(), freeSpace = { Long.MAX_VALUE / 2 })
        val source = DownloadSource { DownloadResponse(200, headers, "hello".byteInputStream()) }
        downloads.start(PageDownload("blob:https://shop.example/1", "microg.apk", null, announced, null, null, null, isPrivate = false, source = source))
        val outcome = runBlocking { withTimeout(30_000) { downloads.outcomes.first() } }
        return outcome as DownloadOutcome.Finished
    }

    @Test
    fun aDownloadSaysHowLongItsFileIsWhateverTheServerSaid() {
        assertEquals(5L, saved("microg.apk").bytes)
        assertEquals(5L, saved("microg.apk", headers = emptyMap(), announced = 0).bytes)
        assertEquals(5L, saved("microg.apk", headers = emptyMap(), announced = 900).bytes)
    }

    @Test
    fun aDownloadIsNamedAsAndroidStoredItInTheEnd() {
        assertEquals("microg (1).apk", savedAs(renamesTo = "microg (1).apk"))
        assertEquals("microg.apk", savedAs(renamesTo = "microg.apk"))
    }

    @Test
    fun aDownloadKeepsItsNameWhenAndroidDoesNotAnswer() {
        assertEquals("microg.apk", savedAs(renamesTo = null))
    }
}
