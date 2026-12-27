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
import java.io.InputStream
import java.util.concurrent.CompletableFuture
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowLog

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class PrivateDownloadPublishingTest {
    internal class HeldMedia : ContentProvider() {
        val added = CopyOnWriteArrayList<Uri>()
        val published = CopyOnWriteArrayList<Uri>()
        val removed = CopyOnWriteArrayList<Uri>()

        @Volatile
        var whilePublishing: (Uri) -> Unit = {}

        override fun onCreate() = true

        override fun insert(uri: Uri, values: ContentValues?): Uri = synchronized(this) { ContentUris.withAppendedId(uri, added.size + 1L).also { added += it } }

        override fun query(uri: Uri, projection: Array<out String>?, selection: String?, selectionArgs: Array<out String>?, sortOrder: String?): Cursor = MatrixCursor(projection ?: emptyArray())

        override fun update(uri: Uri, values: ContentValues?, selection: String?, selectionArgs: Array<out String>?): Int {
            published += uri
            whilePublishing(uri)
            return 1
        }

        override fun delete(uri: Uri, selection: String?, selectionArgs: Array<out String>?): Int {
            removed += uri
            return 1
        }

        override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor =
            ParcelFileDescriptor.open(File.createTempFile("download", null, context!!.cacheDir), ParcelFileDescriptor.MODE_READ_WRITE)

        override fun getType(uri: Uri): String? = null
    }

    private class Engine : DownloadSessions {
        @Volatile
        var knows = true

        @Volatile
        var end: (String) -> Unit = {}

        override fun privateCookieHeader(url: String, session: String): String? = null

        override fun isPrivateSessionLive(session: String): Boolean = session != "s1" || knows

        override fun addPrivateSessionEndListener(listener: (String) -> Unit): AutoCloseable {
            end = listener
            return AutoCloseable {}
        }
    }

    private class Body(private val once: (Moment) -> Unit) : InputStream() {
        private val bytes = "hello".byteInputStream()

        override fun read(): Int = bytes.read()

        override fun read(buffer: ByteArray, offset: Int, length: Int): Int =
            bytes.read(buffer, offset, length).also { once(if (it < 0) Moment.WHOLE else Moment.TRANSFER) }
    }

    private enum class Moment { TRANSFER, WHOLE, PUBLISHING }

    private class Phone {
        val media: HeldMedia = Robolectric.buildContentProvider(HeldMedia::class.java).create("media").get()
        val engine = Engine()
        val downloads = SystemDownloads(RuntimeEnvironment.getApplication(), sessions = engine, maxRunning = 1, freeSpace = { Long.MAX_VALUE / 2 })

        fun start(session: String = "s1", once: (Moment) -> Unit = {}): Long {
            val headers = mapOf("content-length" to listOf("5"), "content-type" to listOf("text/plain"))
            val source = DownloadSource { DownloadResponse(200, headers, Body(once)) }
            val download = PageDownload("blob:https://shop.example/1", NAME, "text/plain", 5, null, null, null, isPrivate = true, privateSession = session, source = source)
            return (downloads.start(download) as DownloadStart.Started).id
        }

        fun closeIncognito() {
            engine.end("s1")
            engine.knows = false
        }

        fun nextOutcome(): IdentifiedOutcome = runBlocking { withTimeout(30_000) { downloads.identifiedOutcomes.first() } }

        fun nothingIsLeftRunning() {
            runBlocking { withTimeout(30_000) { downloads.active.first { it.isEmpty() } } }
            val last = start("s9")
            val outcome = nextOutcome()
            assertEquals(finished(last, media.added.last()), outcome)
        }
    }

    companion object {
        private const val NAME = "secret.txt"
        private val firstFile = ContentUris.withAppendedId(MediaStore.Downloads.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY), 1L)

        private fun failed(id: Long, reason: DownloadFailure) = IdentifiedOutcome(id, DownloadOutcome.Failed(NAME, reason, isPrivate = true))

        private fun finished(id: Long, file: Uri) = IdentifiedOutcome(id, DownloadOutcome.Finished(NAME, file, isPrivate = true, bytes = 5))
    }

    @Test
    fun closingIncognitoAndStartingADownloadNeverWaitForStorage() {
        val phone = Phone()
        val inside = CountDownLatch(1)
        val letGo = CountDownLatch(1)
        val answered = CountDownLatch(1)
        phone.media.whilePublishing = {
            inside.countDown()
            letGo.await(20, TimeUnit.SECONDS)
            answered.countDown()
        }
        val first = phone.start()
        assertTrue(inside.await(20, TimeUnit.SECONDS))
        val second = phone.start("s2")
        phone.closeIncognito()
        assertEquals("the main thread waited until storage had answered", 1L, answered.count)
        letGo.countDown()
        val outcomes = List(2) { phone.nextOutcome() }.associateBy { it.id }
        assertEquals(setOf(first, second), outcomes.keys)
        assertEquals(finished(first, firstFile), outcomes[first])
        assertEquals(emptyList<Uri>(), phone.media.removed)
    }

    @Test
    fun theFileIsShownOnlyWhenItWasWholeBeforeIncognitoEndedAndEveryDownloadComesToAnEnd() {
        val moments = listOf(null) + Moment.entries
        for (ends in moments) for (cancels in moments) for (breaks in listOf(false, true)) {
            val case = "ends $ends, cancelled $cancels, storage breaks $breaks"
            val phone = Phone()
            val known = CompletableFuture<Long>()
            val at: (Moment) -> Unit = { moment ->
                val id = known.get(20, TimeUnit.SECONDS)
                if (ends == moment) phone.closeIncognito()
                if (cancels == moment) phone.downloads.cancel(id)
            }
            phone.media.whilePublishing = { file ->
                if (file == firstFile) {
                    at(Moment.PUBLISHING)
                    if (breaks) error("storage is broken")
                }
            }
            val id = phone.start(once = at).also(known::complete)
            val claimed = ends in listOf(null, Moment.PUBLISHING) && cancels in listOf(null, Moment.PUBLISHING)
            val ended = if (claimed) ends != null else ends != null && ends != Moment.PUBLISHING && (cancels == null || ends <= cancels)
            val outcome = when {
                claimed && !breaks -> finished(id, firstFile)
                ended -> failed(id, DownloadFailure.PrivateSessionEnded)
                claimed && cancels == null -> failed(id, DownloadFailure.Storage)
                else -> null
            }
            if (outcome != null) assertEquals(case, outcome, phone.nextOutcome())
            phone.nothingIsLeftRunning()
            assertEquals(case, claimed, firstFile in phone.media.published)
            assertEquals(case, !claimed || breaks, firstFile in phone.media.removed)
        }
        val lines = ShadowLog.getLogs().map { "${it.msg} ${it.throwable}" }
        for (secret in listOf(NAME, "shop.example")) assertEquals(emptyList<String>(), lines.filter { secret in it })
    }

    @Test
    fun aSessionTheEngineNoLongerKnowsLeavesNothing() {
        for (moment in listOf(Moment.WHOLE, Moment.PUBLISHING)) {
            val phone = Phone()
            val lose: (Moment) -> Unit = { at -> if (at == moment) phone.engine.knows = false }
            phone.media.whilePublishing = { lose(Moment.PUBLISHING) }
            val id = phone.start(once = lose)
            assertEquals(moment.name, failed(id, DownloadFailure.PrivateSessionEnded), phone.nextOutcome())
            assertEquals(moment.name, moment == Moment.PUBLISHING, phone.media.published.isNotEmpty())
            assertEquals(moment.name, listOf(firstFile), phone.media.removed)
        }
    }
}
