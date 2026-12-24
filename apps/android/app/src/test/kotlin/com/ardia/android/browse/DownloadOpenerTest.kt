package com.ardia.android.browse

import android.app.Application
import android.content.ContentProvider
import android.content.ContentValues
import android.content.Intent
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import android.os.Looper
import android.provider.MediaStore
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.ardia.android.ui.BrowserOverlay
import com.ardia.mobile.DownloadRecord
import com.ardia.mobile.DownloadState
import java.time.Duration
import java.util.concurrent.CountDownLatch
import java.util.concurrent.CyclicBarrier
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import kotlin.coroutines.EmptyCoroutineContext
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.asCoroutineDispatcher
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowChoreographer
import org.robolectric.shadows.ShadowLog

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = Application::class)
class DownloadOpenerTest {
    internal class SlowMedia : ContentProvider() {
        val files = linkedMapOf("report.pdf" to 7L, "photo.jpg" to 8L)
        val askedFrom = java.util.concurrent.CopyOnWriteArrayList<Thread>()
        val asked = CountDownLatch(1)

        @Volatile
        var answer = CountDownLatch(1)

        @Volatile
        var neverAnswersFor: String? = null
        val stuck = CountDownLatch(1)
        val letGo = CountDownLatch(1)

        private val onAWorker get() = Thread.currentThread() !== Looper.getMainLooper().thread

        private fun waits() {
            askedFrom += Thread.currentThread()
            asked.countDown()
            if (onAWorker) answer.await(20, TimeUnit.SECONDS)
        }

        override fun onCreate() = true

        override fun query(uri: Uri, projection: Array<out String>?, selection: String?, selectionArgs: Array<out String>?, sortOrder: String?): Cursor {
            if (selectionArgs!!.single() == neverAnswersFor && onAWorker) {
                stuck.countDown()
                letGo.await()
            }
            waits()
            val found = MatrixCursor(arrayOf(MediaStore.MediaColumns._ID))
            files[selectionArgs.single()]?.let { found.addRow(arrayOf(it)) }
            return found
        }

        override fun getType(uri: Uri): String {
            waits()
            return "image/jpeg"
        }

        override fun insert(uri: Uri, values: ContentValues?): Uri? = null

        override fun delete(uri: Uri, selection: String?, selectionArgs: Array<out String>?) = 0

        override fun update(uri: Uri, values: ContentValues?, selection: String?, selectionArgs: Array<out String>?) = 0
    }

    private val media: SlowMedia = Robolectric.buildContentProvider(SlowMedia::class.java).create("media").get()
    private val controller = Robolectric.buildActivity(ComponentActivity::class.java).setup()
    private val activity = controller.get()
    private val threads = Executors.newSingleThreadExecutor()
    private val notices = mutableListOf<String>()
    private var listShown by mutableStateOf(true)
    private var library by mutableStateOf<LibrarySection?>(LibrarySection.Downloads)
    private var listIsAlive = false
    private lateinit var opener: DownloadOpener
    private val report = finished("a", "report.pdf", "application/pdf")
    private val photo = finished("b", "photo.jpg", null)

    private fun finished(id: String, name: String, type: String?) = DownloadRecord(
        id = id, sourceUrl = "https://files.example/$name", fileName = name, mimeType = type, expectedBytes = 1, receivedBytes = 1,
        state = DownloadState.FINISHED, failure = null, startedMs = 1, finishedMs = 2,
    )

    private fun settle() = shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(50))

    private fun showList(worker: CoroutineDispatcher? = threads.asCoroutineDispatcher()) {
        activity.setContent {
            if (listShown) opener = if (worker == null) rememberDownloadOpener({ true }, { notices += it }) else rememberDownloadOpener({ true }, { notices += it }, worker)
        }
        settle()
    }

    private fun showLibrary() {
        ShadowChoreographer.setPaused(true)
        ShadowChoreographer.setFrameDelay(Duration.ofMillis(16))
        val worker = threads.asCoroutineDispatcher()
        activity.setContent {
            BrowserOverlay(visible = library != null) {
                opener = rememberDownloadOpener({ library == LibrarySection.Downloads }, { notices += it }, worker)
                DisposableEffect(Unit) {
                    listIsAlive = true
                    onDispose { listIsAlive = false }
                }
            }
        }
        settle()
    }

    private fun closeLibrary() {
        library = null
        settle()
        assertTrue("the list is gone before it has faded out", listIsAlive)
    }

    private fun tap(record: DownloadRecord) {
        opener.tap(record)
        settle()
    }

    private fun mediaAnswers() {
        media.answer.countDown()
        threads.submit {}.get(20, TimeUnit.SECONDS)
        settle()
    }

    private fun opened(): List<Intent> = generateSequence { shadowOf(activity).nextStartedActivity }.toList()

    private fun waitUntilItOpens(): Intent {
        repeat(4_000) {
            settle()
            opened().singleOrNull()?.let { return it }
            Thread.sleep(5)
        }
        error("the file never opened")
    }

    private fun everyLookupOfTheAppEnds(): Boolean {
        val together = CyclicBarrier(MOST_LOOKUPS)
        val ended = CountDownLatch(MOST_LOOKUPS)
        val takesOnePlace = Runnable {
            if (Looper.myLooper() == null) together.await(10, TimeUnit.SECONDS)
            ended.countDown()
        }
        repeat(MOST_LOOKUPS) { lookups.dispatch(EmptyCoroutineContext, takesOnePlace) }
        return ended.await(10, TimeUnit.SECONDS).also { settle() }
    }

    @After
    fun noLookupOutlivesItsTest() {
        media.letGo.countDown()
        mediaAnswers()
        everyLookupOfTheAppEnds()
        threads.shutdown()
    }

    @Test
    fun theAppKeepsGoingWhileAndroidLooksForTheFile() {
        showList()
        tap(photo)
        assertTrue(media.asked.await(20, TimeUnit.SECONDS))
        settle()
        assertEquals(emptyList<Intent>(), opened())
        mediaAnswers()
        val intent = opened().single()
        assertEquals(Intent.ACTION_VIEW, intent.action)
        assertEquals("8", intent.data?.lastPathSegment)
        assertEquals("image/jpeg", intent.type)
        assertEquals(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK, intent.flags)
        assertEquals(2, media.askedFrom.size)
        assertTrue(media.askedFrom.none { it === Looper.getMainLooper().thread })
        assertEquals(emptyList<String>(), notices)
    }

    @Test
    fun aFileServedOnlyAsBinaryOpensAsWhatItIs() {
        showList()
        tap(finished("c", "photo.jpg", "application/octet-stream"))
        mediaAnswers()
        assertEquals("image/jpeg", opened().single().type)
    }

    @Test
    fun theListsOwnWorkerIsNeverTheMainThread() {
        showList(worker = null)
        tap(report)
        assertTrue(media.asked.await(20, TimeUnit.SECONDS))
        assertNotSame(Looper.getMainLooper().thread, media.askedFrom.first())
        media.answer.countDown()
        assertEquals("7", waitUntilItOpens().data?.lastPathSegment)
    }

    @Test
    fun aSecondTapOnTheSameFileOpensItOnce() {
        showList()
        tap(report)
        tap(report)
        mediaAnswers()
        assertEquals(1, opened().size)
        assertEquals(1, media.askedFrom.size)
        tap(report)
        mediaAnswers()
        assertEquals(1, opened().size)
    }

    @Test
    fun theLastFileTappedIsTheOneThatOpens() {
        showList()
        tap(report)
        tap(photo)
        mediaAnswers()
        assertEquals(emptyList<String>(), notices)
        assertEquals(listOf("8"), opened().map { it.data?.lastPathSegment })
    }

    @Test
    fun aFileOpensWhileTheLookupOfAnotherIsStuck() {
        media.neverAnswersFor = "report.pdf"
        media.answer.countDown()
        showList(worker = null)
        tap(report)
        assertTrue(media.stuck.await(20, TimeUnit.SECONDS))
        tap(photo)
        assertEquals("8", waitUntilItOpens().data?.lastPathSegment)
        assertEquals("the first lookup is still stuck", 1L, media.letGo.count)
        media.letGo.countDown()
        assertTrue(everyLookupOfTheAppEnds())
        assertEquals(emptyList<Intent>(), opened())
        assertEquals(emptyList<String>(), notices)
    }

    @Test
    fun nothingOpensOrIsSaidOnceTheListIsLeft() {
        for (record in listOf(report, finished("c", "gone.txt", null))) {
            media.answer = CountDownLatch(1)
            listShown = true
            showList()
            tap(record)
            listShown = false
            settle()
            mediaAnswers()
            assertEquals(emptyList<Intent>(), opened())
            assertEquals(emptyList<String>(), notices)
        }
    }

    @Test
    fun nothingOpensOrIsSaidWhileDownloadsFadesOut() {
        showLibrary()
        for (record in listOf(report, finished("c", "gone.txt", null))) {
            media.answer = CountDownLatch(1)
            library = LibrarySection.Downloads
            settle()
            tap(record)
            closeLibrary()
            mediaAnswers()
            assertEquals(emptyList<Intent>(), opened())
            assertEquals(emptyList<String>(), notices)
            shadowOf(Looper.getMainLooper()).idleFor(Duration.ofSeconds(1))
            assertFalse(listIsAlive)
        }
    }

    @Test
    fun aFileStillOpensAfterLeavingDownloadsAndComingStraightBack() {
        showLibrary()
        tap(report)
        closeLibrary()
        library = LibrarySection.Downloads
        settle()
        tap(report)
        mediaAnswers()
        assertEquals(listOf("7"), opened().map { it.data?.lastPathSegment })
        tap(photo)
        mediaAnswers()
        assertEquals(listOf("8"), opened().map { it.data?.lastPathSegment })
        assertEquals(emptyList<String>(), notices)
    }

    @Test
    fun anAnswerInTheBackgroundOpensNothingThenOrAfterComingBack() {
        showList()
        tap(report)
        controller.pause().stop()
        mediaAnswers()
        assertNull(shadowOf(activity).nextStartedActivity)
        controller.restart().resume()
        settle()
        assertEquals(emptyList<Intent>(), opened())
        assertEquals(emptyList<String>(), notices)
        tap(report)
        mediaAnswers()
        assertEquals(1, opened().size)
    }

    @Test
    fun aMissingFileAndAMissingAppAreSaidAsBefore() {
        media.answer.countDown()
        showList()
        tap(finished("c", "gone.txt", null))
        mediaAnswers()
        assertEquals(listOf("This file isn’t in Downloads anymore"), notices)
        shadowOf(RuntimeEnvironment.getApplication()).checkActivities(true)
        tap(report)
        mediaAnswers()
        assertEquals("No app can open this file", notices.last())
        assertEquals(2, notices.size)
    }

    @Test
    fun nothingAboutTheFileIsLogged() {
        showList()
        tap(report)
        tap(photo)
        mediaAnswers()
        tap(finished("c", "gone.txt", null))
        mediaAnswers()
        val lines = ShadowLog.getLogs().map { "${it.msg} ${it.throwable}" }
        for (secret in listOf("report.pdf", "photo.jpg", "gone.txt", "files.example", "content://media")) assertEquals(emptyList<String>(), lines.filter { secret in it })
    }
}
