package com.ardia.android.browse

import android.app.Application
import android.content.ContentProvider
import android.content.ContentUris
import android.content.ContentValues
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import android.os.ParcelFileDescriptor
import com.ardia.browser.DownloadResponse
import com.ardia.browser.DownloadSource
import com.ardia.browser.PageDownload
import com.ardia.mobile.DownloadRecord
import com.ardia.mobile.DownloadState
import java.io.File
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicLong
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.joinAll
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = Application::class)
class IncognitoDownloadListTest {
    internal class Media : ContentProvider() {
        private val added = AtomicLong()

        override fun onCreate() = true

        override fun insert(uri: Uri, values: ContentValues?): Uri = ContentUris.withAppendedId(uri, added.incrementAndGet())

        override fun query(uri: Uri, projection: Array<out String>?, selection: String?, selectionArgs: Array<out String>?, sortOrder: String?): Cursor = MatrixCursor(projection ?: emptyArray())

        override fun update(uri: Uri, values: ContentValues?, selection: String?, selectionArgs: Array<out String>?) = 1

        override fun delete(uri: Uri, selection: String?, selectionArgs: Array<out String>?) = 1

        override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor =
            ParcelFileDescriptor.open(File.createTempFile("download", null, context!!.cacheDir), ParcelFileDescriptor.MODE_READ_WRITE)

        override fun getType(uri: Uri): String? = null
    }

    private val job = SupervisorJob()
    private val saved = CopyOnWriteArrayList<DownloadRecord>()
    private val downloads: DownloadCenter
    private val listeners: Set<Job>

    init {
        Robolectric.buildContentProvider(Media::class.java).create("media")
        downloads = DownloadCenter(RuntimeEnvironment.getApplication(), { record -> saved += record }, { null }, CoroutineScope(job + Dispatchers.IO))
        listeners = job.children.toSet()
    }

    private fun download(name: String, isPrivate: Boolean) = runBlocking {
        val headers = mapOf("content-length" to listOf("5"), "content-type" to listOf("text/plain"))
        val started = CountDownLatch(1)
        val source = DownloadSource {
            started.await(20, TimeUnit.SECONDS)
            DownloadResponse(200, headers, "hello".byteInputStream())
        }
        val finished = async(start = CoroutineStart.UNDISPATCHED) { downloads.finished.first() }
        assertTrue(downloads.start(PageDownload("blob:https://shop.example/$name", name, "text/plain", 5, null, null, null, isPrivate, source = source)))
        started.countDown()
        withTimeout(30_000) {
            assertEquals(name, finished.await())
            job.children.filter { it !in listeners }.toList().joinAll()
        }
    }

    @After
    fun stop() = job.cancel()

    @Test
    fun anIncognitoDownloadNeverReachesTheList() {
        download("secret.txt", isPrivate = true)
        assertEquals(emptyList<DownloadRecord>(), saved.toList())
        download("open.txt", isPrivate = false)
        assertEquals(setOf("open.txt" to DownloadState.RUNNING, "open.txt" to DownloadState.FINISHED), saved.map { it.fileName to it.state }.toSet())
    }
}
