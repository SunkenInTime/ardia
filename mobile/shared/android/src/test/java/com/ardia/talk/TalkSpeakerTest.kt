package com.ardia.talk

import java.io.File
import java.io.IOException
import java.io.RandomAccessFile
import java.nio.file.Files
import java.util.concurrent.CancellationException
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class TalkSpeakerTest {
    private class FakeTrack(
        val onHead: () -> Unit,
        private val deadOnPadding: Boolean,
        private val refuseWith: Int?,
        private val startThreshold: Long,
    ) : TalkSpeaker.Track {
        var head = 0L
        var written = 0L
        var output = TalkSpeaker.Output.Speaker
        var playing = false
        var released = false

        override fun write(pcm: FloatArray, offset: Int, count: Int): Int {
            if (deadOnPadding && count == TalkSpeaker.PAD_FRAMES && pcm.all { it == 0f }) return DEAD_OBJECT
            refuseWith?.let { return it }
            written += count
            return count
        }
        override fun play() {
            playing = true
        }
        override fun pause() {
            playing = false
        }
        override fun flush() {}
        override fun release() {
            released = true
        }
        override fun head(): Long = head
        override fun setSpeed(rate: Float) {}
        override fun setMarker(frames: Long) {}
        override fun startThresholdFrames(): Long = startThreshold
    }

    private class FakeSeams : TalkSpeaker.Seams {
        val workQueue = ArrayDeque<() -> Unit>()
        val mainQueue = ArrayDeque<() -> Unit>()
        val later = mutableListOf<Pair<Long, () -> Unit>>()
        val tracks = mutableListOf<FakeTrack>()
        var clock = 0L
        var trackFails = false
        var deadOnPadding = 0
        var refuseWith: Int? = null
        var startThreshold = 0L
        var recordingFailsAfterHeader = false
        var recordingFailsAtHeader = false
        var recordingsClosed = 0
        var beforeEachRecordingWrite: ((Int) -> Unit)? = null
        private var recordingWrites = 0
        var stopped = false

        override fun track(output: TalkSpeaker.Output, onHead: () -> Unit): TalkSpeaker.Track {
            if (trackFails) throw UnsupportedOperationException("no audio track")
            return FakeTrack(onHead, deadOnPadding-- > 0, refuseWith, startThreshold).also {
                it.output = output
                tracks += it
            }
        }
        override fun work(task: () -> Unit): Boolean {
            if (stopped) return false
            workQueue.addLast(task)
            return true
        }
        override fun stopWork() {
            stopped = true
        }
        override fun main(task: () -> Unit) {
            mainQueue.addLast(task)
        }
        override fun mainAfter(millis: Long, task: () -> Unit) {
            later += (clock + millis) to task
        }
        override fun now(): Long = clock
        override fun beforeRecording() {
            recordingWrites += 1
            beforeEachRecordingWrite?.invoke(recordingWrites)
        }

        override fun recordingFile(file: File): RandomAccessFile {
            val failAt = when {
                recordingFailsAtHeader -> 1
                recordingFailsAfterHeader -> 2
                else -> Int.MAX_VALUE
            }
            return object : RandomAccessFile(file, "rw") {
                private var writes = 0

                override fun write(b: ByteArray) {
                    if (++writes >= failAt) throw IOException("no space left on device")
                    super.write(b)
                }

                override fun close() {
                    recordingsClosed += 1
                    super.close()
                }
            }
        }

        fun runAll() {
            while (workQueue.isNotEmpty() || mainQueue.isNotEmpty()) {
                while (workQueue.isNotEmpty()) workQueue.removeFirst()()
                while (mainQueue.isNotEmpty()) mainQueue.removeFirst()()
            }
        }

        fun runOneWork() {
            workQueue.removeFirst()()
        }

        fun runMain() {
            while (mainQueue.isNotEmpty()) mainQueue.removeFirst()()
        }

        fun tickOnly(at: Long) {
            val next = later.minByOrNull { it.first } ?: error("no timer is waiting")
            later.remove(next)
            clock = at
            next.second()
        }

        fun advance(millis: Long) {
            val until = clock + millis
            while (true) {
                val next = later.filter { it.first <= until }.minByOrNull { it.first } ?: break
                later.remove(next)
                clock = maxOf(clock, next.first)
                next.second()
                runAll()
            }
            clock = until
        }
    }

    private class FakeEngine : TalkSpeaker.Engine {
        override val voices = TalkVoiceFolder.VOICES
        val setVoiceCalls = mutableListOf<String>()
        var onSetVoice: (String) -> Unit = {}
        var duringSpeak: (String) -> Unit = {}
        var speakFails = false
        val spoken = mutableListOf<String>()

        override fun setVoice(name: String) {
            setVoiceCalls += name
            onSetVoice(name)
        }
        override fun speak(text: String, onAudio: (FloatArray) -> Boolean) {
            if (speakFails) throw IllegalStateException("Phonon could not speak")
            spoken += text
            duringSpeak(text)
            repeat(3) { if (!onAudio(FloatArray(TalkSpeaker.PREROLL_FRAMES) { 0.1f })) return }
        }
        override fun close() {}
    }

    private val engine = FakeEngine()
    private val seams = FakeSeams()
    private val speaker = TalkSpeaker(engine, seams, "Harper")
    private val failures = mutableListOf<String>()

    init {
        speaker.onFailure = { failures += it }
    }

    @Test
    fun aVoiceRequestArrivingWhileAnotherIsAppliedKeepsItsOwnCallback() {
        var first: Result<Unit>? = null
        var second: Result<Unit>? = null
        var secondSawItsVoice = false
        engine.onSetVoice = { name ->
            if (name == "Juniper") speaker.setVoice("Maeve") { result ->
                second = result
                secondSawItsVoice = engine.setVoiceCalls.lastOrNull() == "Maeve"
            }
        }
        speaker.setVoice("Juniper") { first = it }
        seams.runOneWork()
        seams.runMain()
        assertTrue(first!!.isSuccess)
        assertNull("Maeve's request is still pending once Juniper's result is delivered", second)
        assertEquals("Juniper", speaker.voice)
        seams.runAll()
        assertEquals(listOf("Juniper", "Maeve"), engine.setVoiceCalls)
        assertTrue(first!!.isSuccess)
        assertTrue(second!!.isSuccess)
        assertTrue("the second request completed only once its own voice was set", secondSawItsVoice)
        assertEquals("Maeve", speaker.voice)
    }

    @Test
    fun aSupersededVoiceRequestIsCancelledAndOnlyTheLatestIsApplied() {
        var first: Result<Unit>? = null
        var second: Result<Unit>? = null
        speaker.setVoice("Juniper") { first = it }
        speaker.setVoice("Hugh") { second = it }
        seams.runAll()
        assertTrue(first!!.exceptionOrNull() is CancellationException)
        assertTrue(second!!.isSuccess)
        assertEquals(listOf("Hugh"), engine.setVoiceCalls)
    }

    @Test
    fun aVoiceChangeDuringTheLastBlockIsAppliedOnceGenerationEnds() {
        var changed: Result<Unit>? = null
        engine.duringSpeak = { text -> if (text == "last") speaker.setVoice("Hugh") { changed = it } }
        speaker.play(listOf("first", "last"))
        seams.runAll()
        assertTrue(changed!!.isSuccess)
        assertEquals("Hugh", speaker.voice)
    }

    @Test
    fun aTrackThatDiesOnTheFinalPaddingRestartsAndFinishes() {
        var finished = false
        speaker.onFinished = { finished = true }
        seams.deadOnPadding = 1
        speaker.play(listOf("only"))
        seams.runAll()
        assertEquals("a fresh track took over", 2, seams.tracks.size)
        assertTrue(seams.tracks[0].released)
        val second = seams.tracks[1]
        second.head = second.written
        second.onHead()
        seams.runAll()
        assertTrue(finished)
        assertFalse(speaker.isSpeaking)
        assertTrue(failures.isEmpty())
    }

    @Test
    fun aTrackThatStopsConsumingIsReplacedThenGivenUpOn() {
        speaker.play(listOf("only"))
        seams.runAll()
        repeat(20) { seams.advance(TalkSpeaker.WATCH_MILLIS) }
        assertEquals(TalkSpeaker.MAX_DEAD_RESTARTS + 1, seams.tracks.size)
        assertEquals(listOf("the audio output stopped"), failures)
        assertFalse(speaker.isSpeaking)
        assertTrue(seams.tracks.all { it.released })
    }

    @Test
    fun aPauseIsLeftOutOfTheStallTimeWithoutLosingTheStallBeforeIt() {
        speaker.play(listOf("only"))
        seams.runAll()
        val track = seams.tracks.single()
        track.head = 1
        seams.advance(TalkSpeaker.WATCH_MILLIS)
        seams.advance(TalkSpeaker.WATCH_MILLIS)
        seams.advance(100)
        speaker.pause()
        seams.advance(800)
        speaker.resume()
        seams.advance(2_099)
        assertEquals("the 4 s tick follows 2.2 s of unpaused stall", 1, seams.tracks.size)
        seams.advance(1)
        assertEquals("the 5 s tick follows 3.2 s of unpaused stall, the 1.1 s before the pause included", 2, seams.tracks.size)
    }

    @Test
    fun aWatchTickDuringAPauseKeepsTheStallBeforeThePause() {
        speaker.play(listOf("only"))
        seams.runAll()
        seams.tracks.single().head = 1
        seams.advance(TalkSpeaker.WATCH_MILLIS)
        seams.advance(TalkSpeaker.WATCH_MILLIS)
        seams.advance(100)
        speaker.pause()
        seams.advance(1_400)
        speaker.resume()
        seams.advance(2_499)
        assertEquals("the 5 s tick follows 2.6 s of unpaused stall", 1, seams.tracks.size)
        seams.advance(1)
        assertEquals("the 6 s tick follows 3.6 s, the 1.1 s before the pause included", 2, seams.tracks.size)
    }

    @Test
    fun aLongPauseNeverCountsTowardsAStall() {
        speaker.play(listOf("only"))
        seams.runAll()
        seams.tracks.single().head = 1
        seams.advance(TalkSpeaker.WATCH_MILLIS)
        speaker.pause()
        seams.advance(10 * TalkSpeaker.STALL_MILLIS)
        speaker.resume()
        seams.advance(TalkSpeaker.STALL_MILLIS - 1)
        assertEquals(1, seams.tracks.size)
    }

    @Test
    fun aLateWatchTickRightAfterAudioArrivesLeavesAHealthyTrackAlone() {
        speaker.play(listOf("only"))
        seams.tickOnly(1_000)
        seams.clock = 3_999
        seams.runAll()
        seams.tickOnly(4_000)
        assertEquals("the queue was empty at 1 s and audio arrived at 3.999 s, so nothing has stalled for 3 s", 1, seams.tracks.size)
        seams.advance(TalkSpeaker.STALL_MILLIS)
        assertEquals("3 s of queued audio with the head still now is a stall", 2, seams.tracks.size)
    }

    @Test
    fun firstAudioIsReportedOncePerAnswerEvenWhenATrackIsReplaced() {
        var reports = 0
        speaker.onFirstAudio = { reports++ }
        seams.deadOnPadding = 1
        speaker.play(listOf("only"))
        seams.runAll()
        assertEquals(2, seams.tracks.size)
        assertEquals(1, reports)
        speaker.play(listOf("again"))
        seams.runAll()
        assertEquals(2, reports)
    }

    @Test
    fun aBlockReplayedOnANewTrackIsRecordedOnce() {
        val folder = Files.createTempDirectory("talk-replay").toFile()
        val wav = File(folder, "out.wav")
        seams.deadOnPadding = 1
        assertTrue(speaker.record(wav).isSuccess)
        speaker.play(listOf("first", "second"))
        seams.runAll()
        assertEquals(2, seams.tracks.size)
        assertTrue(speaker.finishRecording().isSuccess)
        val header = java.nio.ByteBuffer.wrap(wav.readBytes(), 40, 4).order(java.nio.ByteOrder.LITTLE_ENDIAN).int
        assertEquals("two blocks of three chunks, each once", 2 * 3 * TalkSpeaker.PREROLL_FRAMES * 2, header)
        assertEquals(44L + header, wav.length())
        folder.deleteRecursively()
    }

    @Test
    fun movingToTheEarpieceMidAnswerRestartsAtTheBlockHeardOnAnEarpieceTrack() {
        val block = 3L * TalkSpeaker.PREROLL_FRAMES
        speaker.play(listOf("first", "second", "third"))
        seams.runAll()
        val first = seams.tracks.single()
        assertEquals(TalkSpeaker.Output.Speaker, first.output)
        first.head = block + 5
        speaker.route(TalkSpeaker.Output.Earpiece)
        seams.runAll()
        assertEquals(2, seams.tracks.size)
        assertTrue(first.released)
        assertEquals(TalkSpeaker.Output.Earpiece, seams.tracks[1].output)
        assertEquals(listOf("first", "second", "third", "second", "third"), engine.spoken)
        repeat(TalkSpeaker.MAX_DEAD_RESTARTS + 2) { index ->
            speaker.route(if (index % 2 == 0) TalkSpeaker.Output.Speaker else TalkSpeaker.Output.Earpiece)
            seams.runAll()
        }
        assertTrue("moving between outputs never counts as a dead track", failures.isEmpty())
        assertTrue(speaker.isSpeaking)
    }

    @Test
    fun movingOutputWhilePausedTakesEffectOnResume() {
        speaker.play(listOf("only"))
        seams.runAll()
        speaker.pause()
        speaker.route(TalkSpeaker.Output.Earpiece)
        seams.runAll()
        assertEquals(1, seams.tracks.size)
        speaker.resume()
        seams.runAll()
        assertEquals(TalkSpeaker.Output.Earpiece, seams.tracks.last().output)
        assertEquals(2, seams.tracks.size)
    }

    @Test
    fun audioTheOldPlaybackWritesAfterAMoveToTheEarNeverReachesTheRecording() {
        val folder = Files.createTempDirectory("talk-generations").toFile()
        val wav = File(folder, "out.wav")
        assertTrue(speaker.record(wav).isSuccess)
        seams.beforeEachRecordingWrite = { write -> if (write == 4) speaker.route(TalkSpeaker.Output.Earpiece) }
        speaker.play(listOf("first", "second"))
        seams.runAll()
        assertEquals(2, seams.tracks.size)
        assertTrue(speaker.finishRecording().isSuccess)
        val data = java.nio.ByteBuffer.wrap(wav.readBytes(), 40, 4).order(java.nio.ByteOrder.LITTLE_ENDIAN).int
        assertEquals("the replay from the first block, and nothing the old worker wrote after the cut", 2 * 3 * TalkSpeaker.PREROLL_FRAMES * 2, data)
        folder.deleteRecursively()
    }

    @Test
    fun aNewAnswerNeverRecordsTheOldAnswersLateAudio() {
        val folder = Files.createTempDirectory("talk-new-answer").toFile()
        val wav = File(folder, "out.wav")
        assertTrue(speaker.record(wav).isSuccess)
        seams.beforeEachRecordingWrite = { write -> if (write == 2) speaker.play(listOf("next")) }
        speaker.play(listOf("first"))
        seams.runAll()
        assertTrue(speaker.finishRecording().isSuccess)
        val data = java.nio.ByteBuffer.wrap(wav.readBytes(), 40, 4).order(java.nio.ByteOrder.LITTLE_ENDIAN).int
        assertEquals("one chunk of the first answer before it was replaced, then all of the next", (1 + 3) * TalkSpeaker.PREROLL_FRAMES * 2, data)
        folder.deleteRecursively()
    }

    @Test
    fun aDeadTrackRestartsFromTheBlockItsHeadHadReached() {
        val firstBlockFrames = 3L * TalkSpeaker.PREROLL_FRAMES
        seams.deadOnPadding = 1
        engine.duringSpeak = { text -> if (text == "third") seams.tracks.first().head = firstBlockFrames + 10 }
        speaker.play(listOf("first", "second", "third"))
        seams.runAll()
        assertEquals(2, seams.tracks.size)
        assertEquals(1, speaker.currentBlock)
        assertEquals(listOf("first", "second", "third", "second", "third"), engine.spoken)
    }

    @Test
    fun firstAudioIsReportedOnlyOnceTheTrackAcceptsSome() {
        var reported = false
        speaker.onFirstAudio = { reported = true }
        seams.refuseWith = INVALID_OPERATION
        speaker.play(listOf("only"))
        seams.runAll()
        assertFalse(reported)
        seams.refuseWith = null
        speaker.play(listOf("again"))
        seams.runAll()
        assertTrue(reported)
    }

    @Test
    fun aShortAnswerIsPrimedToTheTracksStartThresholdSoPlaybackBegins() {
        seams.startThreshold = 40_000L
        var finished = false
        speaker.onFinished = { finished = true }
        speaker.play(listOf("short"))
        seams.runAll()
        val track = seams.tracks.single()
        assertTrue("written ${track.written}", track.written >= 40_000L)
        assertTrue(track.playing)
        track.head = 3L * TalkSpeaker.PREROLL_FRAMES
        track.onHead()
        seams.runAll()
        assertTrue("the answer ends at its speech, not at the priming", finished)
    }

    @Test
    fun aWriteTheTrackRefusesEndsTheAnswerWithoutRetrying() {
        seams.refuseWith = INVALID_OPERATION
        speaker.play(listOf("only"))
        seams.runAll()
        assertEquals(1, seams.tracks.size)
        assertEquals(listOf("the audio output refused the audio (error $INVALID_OPERATION)"), failures)
        assertFalse(speaker.isSpeaking)
        assertTrue(seams.tracks.single().released)
    }

    @Test
    fun aStopFromTheFirstProgressReportReleasesTheNewPlayback() {
        var stopped = false
        speaker.onProgress = { if (!stopped) { stopped = true; speaker.stop() } }
        speaker.play(listOf("first", "second"))
        seams.runAll()
        assertFalse(speaker.isSpeaking)
        assertTrue(seams.tracks.single().released)
        assertEquals(0L, seams.tracks.single().written)
        seams.advance(TalkSpeaker.WATCH_MILLIS * 5)
        assertEquals(1, seams.tracks.size)
    }

    @Test
    fun aNewAnswerStartedFromTheLastProgressReportKeepsItsOwnCompletion() {
        val finished = mutableListOf<String>()
        speaker.onFinished = { finished += "first" }
        speaker.onProgress = { fraction ->
            if (fraction == 1.0 && finished.isEmpty()) {
                speaker.onFinished = { finished += "second" }
                speaker.play(listOf("again"))
            }
        }
        speaker.play(listOf("only"))
        seams.runAll()
        val track = seams.tracks.single()
        track.head = track.written
        track.onHead()
        seams.runAll()
        assertEquals(listOf("first"), finished)
        assertTrue(speaker.isSpeaking)
    }

    @Test
    fun aTrackThatCannotBeMadeReportsAFailureInsteadOfThrowing() {
        seams.trackFails = true
        speaker.play(listOf("only"))
        seams.runAll()
        assertFalse(speaker.isSpeaking)
        assertTrue(failures.single().startsWith("the audio output didn't start"))
    }

    @Test
    fun anEngineFailureEndsSpeakingAndIsReported() {
        engine.speakFails = true
        speaker.play(listOf("only"))
        seams.runAll()
        assertFalse(speaker.isSpeaking)
        assertEquals(listOf("Phonon could not speak"), failures)
        assertTrue(seams.tracks.single().released)
    }

    @Test
    fun aRecordingThatFailedWhileWritingIsReportedWhenTheNextOneReplacesIt() {
        val folder = Files.createTempDirectory("talk-record").toFile()
        val reported = mutableListOf<Throwable>()
        speaker.onRecordingFailed = { reported += it }
        seams.recordingFailsAfterHeader = true
        assertTrue(speaker.record(File(folder, "first.wav")).isSuccess)
        speaker.play(listOf("only"))
        seams.runAll()
        seams.recordingFailsAfterHeader = false
        assertTrue(speaker.record(File(folder, "second.wav")).isSuccess)
        assertEquals(listOf("no space left on device"), reported.map { it.message })
        assertTrue(speaker.finishRecording().isSuccess)
        folder.deleteRecursively()
    }

    @Test
    fun aRecordingWhoseHeaderCannotBeWrittenIsClosedAndReported() {
        val folder = Files.createTempDirectory("talk-record-header").toFile()
        seams.recordingFailsAtHeader = true
        val result = speaker.record(File(folder, "out.wav"))
        assertEquals("no space left on device", result.exceptionOrNull()?.message)
        assertEquals(1, seams.recordingsClosed)
        assertTrue(speaker.finishRecording().isSuccess)
        folder.deleteRecursively()
    }

    @Test
    fun aRecordingThatCannotBeOpenedFailsWithoutStoppingSpeech() {
        val missing = File(File(System.getProperty("java.io.tmpdir"), "talk-no-such-${System.nanoTime()}"), "out.wav")
        assertTrue(speaker.record(missing).isFailure)
        assertNull(speaker.finishRecording().exceptionOrNull())
        speaker.play(listOf("only"))
        seams.runAll()
        assertTrue(speaker.isSpeaking)
        assertTrue(failures.isEmpty())
    }

    private companion object {
        const val DEAD_OBJECT = -6
        const val INVALID_OPERATION = -3
    }
}
