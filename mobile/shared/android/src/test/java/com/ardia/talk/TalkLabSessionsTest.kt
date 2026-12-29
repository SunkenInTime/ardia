package com.ardia.talk

import java.io.File
import java.nio.file.Files
import java.util.Locale
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class TalkLabSessionsTest {
    private class FakeSpeaker(private val recordFails: Boolean = false) : TalkLabSessions.Speaker {
        val recorded = mutableListOf<File>()
        var finished = 0
        var closed = 0

        override fun record(file: File): Result<Unit> {
            if (recordFails) return Result.failure(IllegalStateException("can't open"))
            recorded += file
            file.writeText("wav")
            return Result.success(Unit)
        }
        override fun finishRecording(): Result<Unit> {
            finished += 1
            return Result.success(Unit)
        }
        override fun close() {
            closed += 1
        }
    }

    private val root: File = Files.createTempDirectory("talk-lab").toFile().canonicalFile
    private var clock = 0L
    private val reports = mutableListOf<String>()
    private val sessions = TalkLabSessions(now = { clock }, report = { reports += it })
    private val labFolder = File(root, TalkLabSessions.FOLDER)
    private val outputs = TalkLabSessions.outputs("run.wav", labFolder)!!

    @After
    fun cleanUp() {
        root.deleteRecursively()
    }

    @Test
    fun aRunThatEndsClosesItsSpeakerOnceAndWritesItsBlockLog() {
        val session = sessions.begin(outputs)
        val speaker = FakeSpeaker()
        assertTrue(session.attach(speaker))
        clock = 1_500
        session.noteBlock(0, "Hello.")
        session.end()
        session.end()
        assertEquals(1, speaker.closed)
        assertEquals(1, speaker.finished)
        assertEquals("1.500\t0\tHello.\n", outputs.blockLog.readText())
        assertFalse(session.isLive)
        assertNull(sessions.current)
    }

    @Test
    fun aSessionReplacedBeforeItRecordedLeavesAnEarlierBlockLogAlone() {
        outputs.blockLog.writeText("an earlier run")
        val first = sessions.begin(outputs)
        val second = sessions.begin(null)
        assertFalse(first.isLive)
        assertTrue(second.isLive)
        assertEquals("an earlier run", outputs.blockLog.readText())
        assertEquals(listOf("lab: a newer launch replaces session ${first.id}"), reports)
    }

    @Test
    fun aRecordingThatCouldNotOpenWritesNoBlockLogButTheSpeakerStillCloses() {
        outputs.blockLog.writeText("an earlier run")
        val session = sessions.begin(outputs)
        val speaker = FakeSpeaker(recordFails = true)
        assertTrue(session.attach(speaker))
        session.noteBlock(0, "Hello.")
        session.end()
        assertEquals("an earlier run", outputs.blockLog.readText())
        assertEquals(0, speaker.finished)
        assertEquals(1, speaker.closed)
    }

    @Test
    fun aSessionReplacedMidAnswerFinishesItsRecordingAndClosesItsSpeaker() {
        val first = sessions.begin(outputs)
        val speaker = FakeSpeaker()
        first.attach(speaker)
        first.noteBlock(0, "Hello.")
        sessions.begin(null)
        assertEquals(1, speaker.finished)
        assertEquals(1, speaker.closed)
        assertTrue(outputs.blockLog.readText().endsWith("\t0\tHello.\n"))
    }

    @Test
    fun aSpeakerThatLoadsAfterANewerLaunchIsClosedWithoutRecording() {
        val first = sessions.begin(outputs)
        val second = sessions.begin(null)
        val late = FakeSpeaker()
        assertFalse(first.attach(late))
        assertEquals(1, late.closed)
        assertTrue(late.recorded.isEmpty())
        assertTrue(second.isLive)
    }

    @Test
    fun theBlockLogReadsTheSameInEveryLocale() {
        val before = Locale.getDefault()
        Locale.setDefault(Locale.GERMANY)
        try {
            val session = sessions.begin(outputs)
            session.attach(FakeSpeaker())
            clock = 1_500
            session.noteBlock(0, "Hallo.")
            session.end()
        } finally {
            Locale.setDefault(before)
        }
        assertEquals("1.500\t0\tHallo.\n", outputs.blockLog.readText())
    }

    @Test
    fun recordingsGoOnlyIntoTheLabFolderUnderAPlainName() {
        assertEquals(File(labFolder, "run.wav"), outputs.recording)
        assertEquals(File(labFolder, "run.wav.txt"), outputs.blockLog)
        for (name in listOf("", "run", "run.txt", ".run.wav", "../run.wav", "a/run.wav", "/data/run.wav", "a\\run.wav", "run\u0000.wav", "run.wav/", "x".repeat(200) + ".wav")) {
            assertNull(name, TalkLabSessions.outputs(name, labFolder))
        }
    }

    @Test
    fun aPreviousLabRecordingMayBeReplacedButNoLinkOrFolderIsWrittenThrough() {
        File(labFolder, "again.wav").writeText("an earlier recording")
        File(labFolder, "again.wav.txt").writeText("an earlier list")
        assertNotNull(TalkLabSessions.outputs("again.wav", labFolder))
        assertEquals("an earlier recording", File(labFolder, "again.wav").readText())
        val privateFile = File(root, "app.db").apply { writeText("data") }
        Files.createSymbolicLink(File(labFolder, "linked.wav").toPath(), privateFile.toPath())
        assertNull(TalkLabSessions.outputs("linked.wav", labFolder))
        Files.createSymbolicLink(File(labFolder, "dangling.wav.txt").toPath(), File(root, "not-yet.txt").toPath())
        assertNull(TalkLabSessions.outputs("dangling.wav", labFolder))
        File(labFolder, "hard.wav").writeText("wav")
        Files.createLink(File(labFolder, "hard.wav.txt").toPath(), File(labFolder, "hard.wav").toPath())
        assertNull(TalkLabSessions.outputs("hard.wav", labFolder))
        File(labFolder, "folder.wav").mkdirs()
        assertNull(TalkLabSessions.outputs("folder.wav", labFolder))
        assertEquals("data", privateFile.readText())
    }

    @Test
    fun aLabFolderThatIsALinkOrAFileIsRefused() {
        val elsewhere = File(root, "elsewhere").apply { mkdirs() }
        val linkedFolder = File(root, "linked-lab")
        Files.createSymbolicLink(linkedFolder.toPath(), elsewhere.toPath())
        assertNull(TalkLabSessions.outputs("run.wav", linkedFolder))
        val fileInPlace = File(root, "file-lab").apply { writeText("not a folder") }
        assertNull(TalkLabSessions.outputs("run.wav", fileInPlace))
    }
}
