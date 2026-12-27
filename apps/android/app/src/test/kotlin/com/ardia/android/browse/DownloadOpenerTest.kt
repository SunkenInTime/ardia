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
import com.ardia.android.ui.ComposeFrames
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
import org.junit.Rule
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
    @get:Rule
    val frames = ComposeFrames()

    internal class SlowMedia : ContentProvider() {
        val files = linkedMapOf("report.pdf" to 7L, "photo.jpg" to 8L)
        val added = mutableMapOf<String, Long>()
        val sizes = mutableMapOf<String, Long>()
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
            val wanted = selectionArgs?.single()
            if (wanted != null && wanted == neverAnswersFor && onAWorker) {
                stuck.countDown()
                letGo.await()
            }
            waits()
            val found = MatrixCursor(projection!!)
            for ((name, id) in files) {
                if (wanted == null || wanted == name) found.addRow(arrayOf<Any?>(id, name, added[name] ?: 0L, sizes[name]))
            }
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

    private fun tap(record: DownloadRecord, listed: List<DownloadRecord> = listOf(record)) {
        opener.tap(record, listed)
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

    private fun opensAs(record: DownloadRecord, listed: List<DownloadRecord> = listOf(record)): String? {
        tap(record, listed)
        threads.submit {}.get(20, TimeUnit.SECONDS)
        settle()
        return opened().singleOrNull()?.data?.lastPathSegment
    }

    private fun stored(name: String, id: Long, addedSeconds: Long) {
        media.files[name] = id
        media.added[name] = addedSeconds
    }

    private fun downloaded(name: String, fromSeconds: Long, toSeconds: Long) =
        finished("$name $fromSeconds", name, null).copy(startedMs = fromSeconds * 1000, finishedMs = toSeconds * 1000)

    @Test
    fun aFileAndroidStoredUnderAnotherNameStillOpens() {
        media.answer.countDown()
        stored("microg (1).apk", 20, addedSeconds = 101)
        stored("photo (1).png", 21, addedSeconds = 201)
        stored("two  spaces.txt", 22, addedSeconds = 301)
        stored("a.tar (12).gz", 23, addedSeconds = 401)
        showList()
        assertEquals("20", opensAs(downloaded("microg.apk", 100, 160)))
        assertEquals("21", opensAs(downloaded("Photo.PNG", 200, 260)))
        assertEquals("22", opensAs(downloaded("two spaces.txt", 300, 360)))
        assertEquals("23", opensAs(downloaded("a.tar.gz", 400, 460)))
        assertEquals(emptyList<String>(), notices)
    }

    @Test
    fun filesWhoseNamesTidyToTheSameEachOpenFromTheirOwnRow() {
        media.answer.countDown()
        stored("two  spaces.txt", 20, addedSeconds = 101)
        stored("two   spaces.txt", 21, addedSeconds = 201)
        showList()
        assertEquals("20", opensAs(downloaded("two spaces.txt", 100, 110)))
        assertEquals("21", opensAs(downloaded("two spaces.txt", 200, 210)))
    }

    @Test
    fun aDeletedDownloadsRowDoesNotOpenANewerFileWithItsName() {
        media.answer.countDown()
        val old = downloaded("report.pdf", 100, 110)
        val new = downloaded("report.pdf", 500, 510)
        stored("report.pdf", 20, addedSeconds = 501)
        showList()
        assertEquals("20", opensAs(new, listOf(new, old)))
        assertEquals(emptyList<String>(), notices)
        assertNull(opensAs(old, listOf(new, old)))
        assertEquals(listOf("This file isn\u2019t in Downloads anymore"), notices)
        stored("report (1).pdf", 21, addedSeconds = 101)
        assertEquals("its own file wins", "21", opensAs(old, listOf(new, old)))
        val next = downloaded("report (1).pdf", 98, 105)
        assertNull("the file of another row", opensAs(old, listOf(new, next, old)))
        val restored = downloaded("report (1).pdf", 700, 710)
        assertNull("the file of another row, whose time changed", opensAs(old, listOf(new, restored, old)))
        stored("report.pdf", 20, addedSeconds = 9_000)
        assertEquals("a file whose time changed still opens", "20", opensAs(old, listOf(new, next, old)))
        val right = downloaded("report.pdf", 111, 115)
        stored("report.pdf", 22, addedSeconds = 110)
        assertEquals("22", opensAs(right, listOf(right, old)))
        media.files -= "report (1).pdf"
        assertNull("one right after the other", opensAs(old, listOf(right, old)))
    }

    @Test
    fun aRestoredFileOpensFromTheRowThatHasItsSize() {
        media.answer.countDown()
        val old = downloaded("report.pdf", 100, 110).copy(expectedBytes = 7, receivedBytes = 7)
        val new = downloaded("report.pdf", 500, 510).copy(expectedBytes = 9, receivedBytes = 9)
        stored("report.pdf", 20, addedSeconds = 501)
        showList()
        assertEquals("without a size the time decides", "20", opensAs(new, listOf(new, old)))
        assertNull(opensAs(old, listOf(new, old)))
        media.sizes["report.pdf"] = 7
        assertEquals("20", opensAs(old, listOf(new, old)))
        assertNull("the older download's file", opensAs(new, listOf(new, old)))
        val unsure = new.copy(expectedBytes = null)
        assertEquals("a size that may be wrong leaves it to the time", "20", opensAs(unsure, listOf(unsure, old)))
        assertNull(opensAs(old, listOf(unsure, old)))
        media.sizes["report.pdf"] = 9
        assertEquals("20", opensAs(new, listOf(new, old)))
        assertNull("the newer download's file", opensAs(old, listOf(new, old)))
    }

    @Test
    fun anotherFileNeverOpensInstead() {
        media.answer.countDown()
        stored("report (1).pdf", 20, addedSeconds = 500)
        stored("report (2).pdf", 21, addedSeconds = 50)
        stored("report (1) copy.pdf", 22, addedSeconds = 101)
        stored("report.zip", 23, addedSeconds = 101)
        media.files -= "report.pdf"
        showList()
        assertNull("files from another time", opensAs(downloaded("report.pdf", 100, 160)))
        stored("report (3).pdf", 24, addedSeconds = 102)
        assertEquals("24", opensAs(downloaded("report.pdf", 100, 160)))
        stored("report (4).pdf", 25, addedSeconds = 103)
        assertNull("two files fit", opensAs(downloaded("report.pdf", 100, 160)))
        stored("report.pdf", 26, addedSeconds = 900)
        assertEquals("the file that has the name wins", "26", opensAs(downloaded("report.pdf", 100, 160)))
        assertEquals(List(2) { "This file isn\u2019t in Downloads anymore" }, notices)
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
