package com.ardia.android.browse

import android.app.Application
import com.ardia.android.ui.failedDownloadDetail
import com.ardia.browser.DownloadResponse
import com.ardia.browser.DownloadSource
import com.ardia.browser.PageDownload
import com.ardia.browser.SystemDownloads
import com.ardia.mobile.DownloadRecord
import com.ardia.mobile.DownloadState
import java.io.InputStream
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = Application::class)
class DownloadRecordsTest {
    private class Transfer(val name: String, val beforePublish: () -> Unit = {}) {
        val reading = CountDownLatch(1)
        val release = CountDownLatch(1)

        private val body = object : InputStream() {
            override fun read(): Int {
                reading.countDown()
                release.await(10, TimeUnit.SECONDS)
                return -1
            }
        }

        fun download(isPrivate: Boolean) = PageDownload(
            url = "https://files.example/$name",
            fileName = name,
            mimeType = "application/octet-stream",
            contentLength = 0L,
            userAgent = null,
            contentDisposition = null,
            referer = null,
            isPrivate = isPrivate,
            source = DownloadSource { DownloadResponse(200, emptyMap(), body, beforePublish) },
        )
    }

    private val main = Executors.newSingleThreadExecutor().asCoroutineDispatcher()
    private val scope = CoroutineScope(SupervisorJob() + main)
    private val saved = CopyOnWriteArrayList<DownloadRecord>()
    private val app = RuntimeEnvironment.getApplication()
    private val system = SystemDownloads(app, maxRunning = 1, freeSpace = { Long.MAX_VALUE })
    private val center = runBlocking(main) {
        DownloadCenter(scope, system) { record ->
            if (record.state == DownloadState.RUNNING) delay(100)
            saved += record
        }
    }

    @After
    fun stop() {
        scope.cancel()
        main.close()
    }

    private fun start(transfer: Transfer, isPrivate: Boolean = false): Long = runBlocking(main) {
        assertTrue(center.start(transfer.download(isPrivate)))
        center.active.value.last().id
    }

    private fun waitUntil(met: () -> Boolean) {
        val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(10)
        while (!met() && System.nanoTime() < deadline) Thread.sleep(5)
        assertTrue("saved so far: $saved", met())
    }

    private fun states(name: String) = saved.filter { it.fileName == name }.map { it.state }

    private fun finishAnotherAfter(vararg ids: Long) {
        waitUntil { ids.none(center::isTracking) }
        val last = Transfer("last.bin")
        start(last)
        last.release.countDown()
        waitUntil { states("last.bin").size == 2 }
    }

    @Test
    fun aCancelledDownloadIsSavedAsCancelledAfterItsRunningRecord() {
        val transfer = Transfer("a.bin")
        val id = start(transfer)
        assertTrue(transfer.reading.await(10, TimeUnit.SECONDS))
        center.cancel(id)
        transfer.release.countDown()
        finishAnotherAfter(id)
        assertEquals(listOf(DownloadState.RUNNING, DownloadState.CANCELLED), states("a.bin"))
        val (running, cancelled) = saved.filter { it.fileName == "a.bin" }
        assertEquals(running.id, cancelled.id)
        assertNotNull(cancelled.finishedMs)
        assertEquals("Cancelled", failedDownloadDetail(cancelled))
        assertEquals("files.example", failedDownloadDetail(cancelled.copy(state = DownloadState.FAILED)))
    }

    @Test
    fun aDownloadCancelledWhileItWaitsItsTurnIsSavedAsCancelled() {
        val first = Transfer("first.bin")
        val finishing = start(first)
        assertTrue(first.reading.await(10, TimeUnit.SECONDS))
        val queued = start(Transfer("queued.bin"))
        center.cancel(queued)
        first.release.countDown()
        finishAnotherAfter(finishing, queued)
        assertEquals(listOf(DownloadState.RUNNING, DownloadState.CANCELLED), states("queued.bin"))
        assertEquals(listOf(DownloadState.RUNNING, DownloadState.FINISHED), states("first.bin"))
    }

    @Test
    fun aCancelJustBeforeTheFileIsKeptWins() {
        var id = 0L
        val transfer = Transfer("a.bin") { center.cancel(id) }
        id = start(transfer)
        transfer.release.countDown()
        finishAnotherAfter(id)
        assertEquals(listOf(DownloadState.RUNNING, DownloadState.CANCELLED), states("a.bin"))
    }

    @Test
    fun aCancelAfterTheFileIsKeptLeavesItFinished() {
        val transfer = Transfer("a.bin")
        val id = start(transfer)
        runBlocking(main) {
            transfer.release.countDown()
            waitUntil { center.active.value.isEmpty() }
            center.cancel(id)
        }
        finishAnotherAfter(id)
        assertEquals(listOf(DownloadState.RUNNING, DownloadState.FINISHED), states("a.bin"))
    }

    @Test
    fun aCancelledPrivateDownloadIsNeverSaved() {
        val transfer = Transfer("secret.bin")
        val id = start(transfer, isPrivate = true)
        assertTrue(transfer.reading.await(10, TimeUnit.SECONDS))
        center.cancel(id)
        transfer.release.countDown()
        finishAnotherAfter(id)
        assertEquals(setOf("last.bin"), saved.map { it.fileName }.toSet())
    }
}
