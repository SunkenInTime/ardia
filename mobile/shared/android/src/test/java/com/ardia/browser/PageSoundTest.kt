package com.ardia.browser

import java.io.File
import java.util.concurrent.TimeUnit
import org.json.JSONArray
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PageSoundTest {
    private val told = mutableListOf<Pair<String, String>>()
    private var changes = 0
    private var clock = 0L
    private val sound = PageSound<String>({ frame, text -> told += frame to text }, { clock }) { changes++ }

    @Test
    fun aPageSoundsWhileAnyOfItsFramesSaysItPlays() {
        assertTrue(sound.heard("sound:1", "top"))
        assertTrue(sound.heard("sound:1", "ad"))
        assertTrue(sound.isSounding)
        assertTrue(sound.heard("sound:0", "top"))
        assertTrue(sound.isSounding)
        assertTrue(sound.heard("sound:0", "ad"))
        assertFalse(sound.isSounding)
        assertEquals(2, changes)
    }

    @Test
    fun pauseIsToldOnceAndOnlyToFramesThatPlay() {
        sound.heard("sound:1", "top")
        sound.heard("sound:1", "ad")
        sound.heard("sound:0", "ad")
        sound.pause()
        sound.pause()
        assertEquals(listOf("top" to "sound:pause"), told)
        assertFalse(sound.isSounding)
    }

    @Test
    fun aFrameThatKeepsPlayingAfterPauseIsHeardAgain() {
        sound.heard("sound:1", "top")
        sound.pause()
        sound.heard("sound:1", "top")
        assertTrue(sound.isSounding)
    }

    @Test
    fun aReportSentBeforeThePauseLandedIsSettledByTheAnswerToIt() {
        sound.heard("sound:1", "top")
        sound.pause()
        sound.heard("sound:0", "top")
        sound.heard("sound:1", "top")
        sound.heard("sound:0", "top")
        assertFalse(sound.isSounding)
    }

    @Test
    fun aFrameCannotClaimAnythingButSoundAndQuiet() {
        sound.heard("sound:1", "top")
        sound.pause()
        val before = changes
        assertTrue(sound.heard("sound:resumable", "top"))
        assertTrue(sound.heard("sound:play", "top"))
        assertTrue(sound.heard("sound:pause", "top"))
        assertFalse(sound.isSounding)
        assertEquals(before, changes)
        assertEquals(listOf("top" to "sound:pause"), told)
    }

    @Test
    fun aFrameThatStopsReportingIsForgotten() {
        sound.heard("sound:1", "top")
        clock = PageSound.SILENT_AFTER_MILLIS
        sound.forgetSilentFrames()
        assertTrue(sound.isSounding)
        clock = PageSound.SILENT_AFTER_MILLIS + 1
        sound.forgetSilentFrames()
        assertFalse(sound.isSounding)
        assertEquals(2, changes)
        sound.forgetSilentFrames()
        assertEquals(2, changes)
    }

    @Test
    fun aFrameThatKeepsReportingIsKept() {
        sound.heard("sound:1", "top")
        clock = 60_000
        sound.heard("sound:1", "top")
        clock = 120_000
        sound.forgetSilentFrames()
        assertTrue(sound.isSounding)
        assertEquals(1, changes)
    }

    @Test
    fun onlyTheFrameThatWentSilentIsForgotten() {
        sound.heard("sound:1", "gone")
        clock = 60_000
        sound.heard("sound:1", "top")
        clock = 100_000
        sound.forgetSilentFrames()
        assertTrue(sound.isSounding)
        assertEquals(1, changes)
        sound.pause()
        assertEquals(listOf("top" to "sound:pause"), told)
    }

    @Test
    fun framesThatWentSilentGiveTheirPlacesBack() {
        for (index in 0 until PageSound.MOST_FRAMES) sound.heard("sound:1", "gone$index")
        sound.heard("sound:1", "top")
        clock = PageSound.SILENT_AFTER_MILLIS + 1
        sound.forgetSilentFrames()
        assertFalse(sound.isSounding)
        sound.heard("sound:1", "top")
        assertTrue(sound.isSounding)
    }

    @Test
    fun framesBeyondTheCapAreNotKept() {
        for (index in 0 until PageSound.MOST_FRAMES + 10) sound.heard("sound:1", "frame$index")
        for (index in 0 until PageSound.MOST_FRAMES) sound.heard("sound:0", "frame$index")
        assertFalse(sound.isSounding)
        sound.heard("sound:1", "frame${PageSound.MOST_FRAMES + 3}")
        assertTrue(sound.isSounding)
    }

    @Test
    fun aClosedPageForgetsItsFramesAndSaysSoOnce() {
        sound.heard("sound:1", "top")
        sound.reset()
        sound.reset()
        assertFalse(sound.isSounding)
        assertEquals(2, changes)
    }

    @Test
    fun everySharedHostileValueLeavesThePageQuiet() {
        val hostile = sharedHostileStrings()
        assertTrue("the shared list loaded", hostile.size > 50)
        for ((id, value) in hostile) {
            sound.heard(value, id)
            sound.heard("sound:$value", id)
            sound.heard("sound:1$value", id)
        }
        assertFalse(sound.isSounding)
        assertEquals(0, changes)
        assertFalse(sound.heard("blob:1", "top"))
        assertFalse(sound.heard(null, "top"))
    }

    private fun sharedHostileStrings(): List<Pair<String, String>> {
        var root: File? = File("").absoluteFile
        while (root != null && !File(root, "tools/checks/security/hostile-inputs.mjs").exists()) root = root.parentFile
        val module = File(root ?: error("the repo root was not found"), "tools/checks/security/hostile-inputs.mjs")
        val process = ProcessBuilder(
            "node",
            "--input-type=module",
            "-e",
            "const m = await import(process.argv[1]); console.log(JSON.stringify(m.HOSTILE_STRINGS.map((v) => [v.id, v.value])))",
            module.toURI().toString(),
        ).redirectErrorStream(true).start()
        val output = process.inputStream.bufferedReader().readText()
        assertTrue("node finished", process.waitFor(30, TimeUnit.SECONDS))
        assertEquals(output, 0, process.exitValue())
        val rows = JSONArray(output.trim())
        return (0 until rows.length()).map { rows.getJSONArray(it).let { row -> row.getString(0) to row.getString(1) } }
    }
}
