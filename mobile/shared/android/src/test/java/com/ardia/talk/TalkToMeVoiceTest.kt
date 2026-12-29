package com.ardia.talk

import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.File
import java.time.LocalDateTime
import java.io.IOException
import java.io.InputStream
import java.nio.file.Files
import java.security.MessageDigest
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class TalkToMeVoiceTest {
    private val contents = linkedMapOf("config.json" to "{}", "model.q8.gguf" to "weights".repeat(400))
    private val pinned = contents.map { (path, text) -> TalkVoiceFolder.Pinned(path, text.length.toLong(), sha256(text.toByteArray())) }
    private val pack = ByteArrayOutputStream().also { bytes ->
        ZipOutputStream(bytes).use { zip ->
            for ((path, text) in contents) {
                zip.putNextEntry(ZipEntry(path).apply { timeLocal = LocalDateTime.of(1980, 1, 1, 0, 0) })
                zip.write(text.toByteArray())
                zip.closeEntry()
            }
        }
    }.toByteArray()
    private val pin = TalkVoicePack.Pin("https://voices.example/pack.zip", pack.size.toLong(), sha256(pack))
    private val root: File = Files.createTempDirectory("talk-voice").toFile()
    private val store = File(root, "store")

    private class Seams : TalkToMeVoice.Seams {
        val work = ArrayDeque<() -> Unit>()
        val main = ArrayDeque<() -> Unit>()
        val counts = mutableListOf<String>()
        override fun work(task: () -> Unit) {
            work.addLast(task)
        }
        override fun main(task: () -> Unit) {
            main.addLast(task)
        }
        override fun now(): Long = 0
        override fun count(name: String) {
            counts += name
        }
        fun runAll() {
            while (work.isNotEmpty() || main.isNotEmpty()) {
                while (work.isNotEmpty()) work.removeFirst()()
                while (main.isNotEmpty()) main.removeFirst()()
            }
        }
    }

    private val seams = Seams()
    private var serve: (String) -> TalkVoiceDownload.Response = { TalkVoiceDownload.Response(200, null, pack.size.toLong(), ByteArrayInputStream(pack)) }
    private val scratch = File(root, "scratch")
    private val voice = TalkToMeVoice(store, { TalkVoiceDownload(store, scratch, { serve(it) }, pin, pinned) { Long.MAX_VALUE } }, seams, pack.size.toLong(), pinned, scratch)
    private val seen = mutableListOf<TalkToMeVoice.State>()

    init {
        voice.listen { seen += it }
    }

    @After
    fun cleanUp() {
        root.deleteRecursively()
    }

    @Test
    fun nothingDownloadsUntilAsked() {
        voice.refresh()
        seams.runAll()
        assertEquals(TalkToMeVoice.State.Absent(pack.size.toLong()), voice.state)
        assertFalse(store.exists() && store.listFiles().orEmpty().any { it.name.startsWith("voice-") })
    }

    @Test
    fun aDownloadShowsItsProgressThenCountsTheVoiceAsInOnlyOnceStaged() {
        voice.start()
        assertEquals(TalkToMeVoice.State.Downloading(0.0), voice.state)
        seams.runAll()
        assertEquals(TalkToMeVoice.State.Ready(pinned.sumOf { it.bytes }), voice.state)
        assertTrue(seen.any { it is TalkToMeVoice.State.Downloading && it.fraction == 1.0 })
        assertEquals(listOf("voice_downloads"), seams.counts)
        val again = TalkToMeVoice(store, { error("no download when the voice is in") }, seams, pack.size.toLong(), pinned)
        again.refresh()
        seams.runAll()
        assertTrue(again.isReady)
    }

    @Test
    fun aNetworkFailureAndAnyOtherFailureEachSayTheirMessageAndStayUntilTriedAgain() {
        serve = { throw IOException("offline") }
        voice.start()
        seams.runAll()
        assertEquals(TalkToMeVoice.State.Failed(TalkToMeVoice.CHECK_CONNECTION), voice.state)
        voice.refresh()
        seams.runAll()
        assertEquals(TalkToMeVoice.State.Failed(TalkToMeVoice.CHECK_CONNECTION), voice.state)
        serve = { TalkVoiceDownload.Response(200, null, null, ByteArrayInputStream(pack.copyOf().also { it[it.size / 2] = (it[it.size / 2].toInt() xor 1).toByte() })) }
        voice.start()
        seams.runAll()
        assertEquals(TalkToMeVoice.State.Failed(TalkToMeVoice.TRY_LATER), voice.state)
        assertEquals(listOf("download_failed", "download_failed"), seams.counts)
        assertNull(TalkVoiceFolder.staged(store, pinned))
    }

    @Test
    fun aCancelledDownloadEndsAbsentAndIsNeitherCountedNorStaged() {
        val body = object : InputStream() {
            private val source = ByteArrayInputStream(pack)
            override fun read(): Int = source.read()
            override fun read(buffer: ByteArray, offset: Int, length: Int): Int = source.read(buffer, offset, minOf(length, 32)).also { if (source.available() < pack.size / 2) voice.cancel() }
        }
        serve = { TalkVoiceDownload.Response(200, null, pack.size.toLong(), body) }
        voice.start()
        seams.runAll()
        assertEquals(TalkToMeVoice.State.Absent(pack.size.toLong()), voice.state)
        assertTrue(seams.counts.isEmpty())
        assertNull(TalkVoiceFolder.staged(store, pinned))
    }

    @Test
    fun removingTheVoiceDeletesItAndAPinChangeDropsTheOldCopy() {
        voice.start()
        seams.runAll()
        assertTrue(voice.isReady)
        voice.remove()
        seams.runAll()
        assertEquals(TalkToMeVoice.State.Absent(pack.size.toLong()), voice.state)
        assertNull(TalkVoiceFolder.staged(store, pinned))
        assertTrue(store.listFiles().orEmpty().none { it.name.startsWith("voice-") })

        voice.start()
        seams.runAll()
        val newPins = pinned.map { if (it.path == "config.json") it.copy(sha256 = "0".repeat(64)) else it }
        val repinned = TalkToMeVoice(store, { error("not downloading") }, seams, pack.size.toLong(), newPins)
        repinned.refresh()
        seams.runAll()
        assertEquals(TalkToMeVoice.State.Absent(pack.size.toLong()), repinned.state)
        assertTrue("the copy made for the old pins is gone", store.listFiles().orEmpty().none { it.name.startsWith("voice-") })
    }

    @Test
    fun anArchiveLeftByAKilledDownloadIsReclaimedOnTheNextCheckAndOnRemove() {
        fun leftOver() = File(scratch, "voice-pack-killed.zip").apply { parentFile!!.mkdirs(); writeText("half a pack") }
        val stale = leftOver()
        voice.refresh()
        seams.runAll()
        assertFalse("the check reclaims it", stale.exists())
        voice.start()
        seams.runAll()
        assertTrue(voice.isReady)
        val again = leftOver()
        voice.refresh()
        seams.runAll()
        assertFalse("also with the voice already in", again.exists())
        val third = leftOver()
        voice.remove()
        seams.runAll()
        assertFalse("Remove reclaims it too", third.exists())
    }

    private fun sha256(bytes: ByteArray) = MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }
}
