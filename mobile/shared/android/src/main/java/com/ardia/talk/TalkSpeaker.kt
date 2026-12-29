package com.ardia.talk

import android.media.AudioTrack
import androidx.annotation.MainThread
import java.io.File
import java.io.RandomAccessFile
import java.util.concurrent.CancellationException
import java.util.concurrent.TimeUnit
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock

@MainThread
class TalkSpeaker internal constructor(
    private val engine: Engine,
    private val seams: Seams,
    initialVoice: String,
) {
    interface Engine {
        val voices: List<String>
        fun setVoice(name: String)
        fun speak(text: String, onAudio: (FloatArray) -> Boolean)
        fun close()
    }

    interface Track {
        fun write(pcm: FloatArray, offset: Int, count: Int): Int
        fun play()
        fun pause()
        fun flush()
        fun release()
        fun head(): Long
        fun setSpeed(rate: Float)
        fun setMarker(frames: Long)
        fun startThresholdFrames(): Long
    }

    interface Seams {
        fun track(output: Output, onHead: () -> Unit): Track
        fun work(task: () -> Unit): Boolean
        fun stopWork()
        fun main(task: () -> Unit)
        fun mainAfter(millis: Long, task: () -> Unit)
        fun now(): Long
        fun audioPriority() {}
        fun recordingFile(file: File): RandomAccessFile = RandomAccessFile(file, "rw")
        fun beforeRecording() {}
    }

    var isSpeaking = false
        private set
    var isPaused = false
        private set
    var voice: String = initialVoice
        private set
    var currentBlock = 0
        private set
    var blocks: List<String> = emptyList()
        private set
    val voices: List<String> get() = engine.voices

    var onFinished: (() -> Unit)? = null
    var onFirstAudio: ((Long) -> Unit)? = null
    var onFailure: ((String) -> Unit)? = null
    var onUtterance: ((Int, String) -> Unit)? = null
    var onProgress: ((Double) -> Unit)? = null
    var onStopped: ((Long) -> Unit)? = null
    var onRecordingFailed: ((Throwable) -> Unit)? = null

    enum class Output { Speaker, Earpiece }

    var output: Output = Output.Speaker
        private set

    var rate: Float = 1f
        set(value) {
            field = if (value.isFinite()) value.coerceIn(MIN_RATE, MAX_RATE) else 1f
            playback?.applyRate(field)
        }

    private var playback: Playback? = null
    private var needsRestart = false
    private var pendingCut: Long? = null
    private var deadRestarts = 0
    private var stallSince = 0L
    private var stallAnchored = false
    private var answerHeard = false
    private var pausedAt = -1L
    private var closed = false
    private var recorder: TalkRecorder? = null

    private class VoiceRequest(val name: String, val waiters: List<(Result<Unit>) -> Unit>)

    private val voiceLock = Any()
    private var pendingVoice: VoiceRequest? = null

    fun setVoice(name: String, done: ((Result<Unit>) -> Unit)? = null) {
        val chosen = TalkVoiceFolder.voiceName(name)?.takeIf { it in engine.voices }
        if (chosen == null || closed) {
            done?.invoke(Result.failure(IllegalArgumentException("no voice named that")))
            return
        }
        val request = VoiceRequest(chosen, listOfNotNull(done))
        val superseded = synchronized(voiceLock) { pendingVoice.also { pendingVoice = request } }
        superseded?.waiters?.forEach { it(Result.failure(CancellationException("a later voice change replaced this one"))) }
        if (!seams.work { applyRequestedVoice() }) failPendingVoice("Talk to Me is closed")
    }

    fun record(file: File): Result<Unit> {
        finishRecording().onFailure { onRecordingFailed?.invoke(it) }
        return runCatching { TalkRecorder.open(seams.recordingFile(file)) }.onSuccess { recorder = it }.map { }
    }

    fun finishRecording(): Result<Unit> {
        val ending = recorder ?: return Result.success(Unit)
        recorder = null
        return ending.finish()
    }

    fun play(texts: List<String>, from: Int = 0) {
        deadRestarts = 0
        answerHeard = false
        start(texts, from)
    }

    fun pause() {
        if (!isSpeaking || isPaused) return
        isPaused = true
        pausedAt = seams.now()
        playback?.pause()
    }

    fun resume() {
        if (!isSpeaking || !isPaused) return
        isPaused = false
        if (pausedAt >= 0) stallSince += seams.now() - pausedAt
        pausedAt = -1L
        val current = playback
        if (needsRestart || current == null) {
            start(blocks, currentBlock, pendingCut)
            return
        }
        if (!current.resume()) restartAfterDeadTrack(current)
    }

    fun route(to: Output) {
        if (to == output) return
        output = to
        val current = playback ?: return
        if (!isSpeaking) return
        current.blockAt(current.head())?.takeIf { it > currentBlock }?.let { currentBlock = it }
        restartAt(current.recordingOffset(currentBlock))
    }

    private fun restartAt(cut: Long?) {
        if (isPaused) {
            needsRestart = true
            pendingCut = cut
        } else {
            start(blocks, currentBlock, cut)
        }
    }

    fun stop() {
        halt()
        blocks = emptyList()
        currentBlock = 0
    }

    fun close() {
        if (closed) return
        stop()
        finishRecording()
        closed = true
        failPendingVoice("Talk to Me is closed")
        seams.work { engine.close() }
        seams.stopWork()
    }

    private fun start(texts: List<String>, from: Int, cutTo: Long? = null) {
        halt()
        if (closed) return
        val begun = recorder?.begin(cutTo)
        blocks = texts.map { it.trim() }.filter { it.isNotEmpty() }
        val first = from.coerceAtLeast(0)
        if (first >= blocks.size) return
        val current = try {
            Playback(rate, recorder, begun)
        } catch (failure: Exception) {
            blocks = emptyList()
            onFailure?.invoke("the audio output didn't start: ${failure.message ?: failure.javaClass.simpleName}")
            return
        }
        currentBlock = first
        isSpeaking = true
        isPaused = false
        playback = current
        reportProgress()
        val queued = blocks
        if (!seams.work { drain(current, queued, first) }) {
            failed(current, "Talk to Me is closed")
            return
        }
        stallSince = seams.now()
        stallAnchored = false
        pausedAt = -1L
        watch(current, -1L)
    }

    private fun halt() {
        needsRestart = false
        pendingCut = null
        isSpeaking = false
        isPaused = false
        val ending = playback ?: return
        playback = null
        val stoppedAt = seams.now()
        ending.cancel()
        val queued = seams.work {
            ending.release()
            val waited = seams.now() - stoppedAt
            seams.main { onStopped?.invoke(waited) }
        }
        if (!queued) ending.release()
    }

    private fun drain(current: Playback, queued: List<String>, from: Int) {
        try {
            seams.audioPriority()
            var index = from
            while (index < queued.size && !current.ended) {
                applyRequestedVoice()
                val block = index
                seams.main { if (playback === current) onUtterance?.invoke(block, queued[block]) }
                engine.speak(queued[block]) { pcm -> current.write(pcm, block) }
                if (current.ended) break
                index++
            }
            if (!current.ended) current.finishWriting()
        } catch (failure: Exception) {
            seams.main { failed(current, failure.message ?: failure.javaClass.simpleName) }
            return
        }
        val refused = current.refused
        when {
            refused != null -> seams.main { failed(current, "the audio output refused the audio (error $refused)") }
            current.dead -> seams.main { restartAfterDeadTrack(current) }
            !current.cancelled -> seams.main { settleIfDone(current) }
        }
    }

    private fun applyRequestedVoice() {
        val request = synchronized(voiceLock) { pendingVoice.also { pendingVoice = null } } ?: return
        val result = runCatching { engine.setVoice(request.name) }
        seams.main {
            if (result.isSuccess) voice = request.name
            request.waiters.forEach { it(result) }
        }
    }

    private fun failPendingVoice(message: String) {
        val request = synchronized(voiceLock) { pendingVoice.also { pendingVoice = null } } ?: return
        request.waiters.forEach { it(Result.failure(IllegalStateException(message))) }
    }

    private fun watch(current: Playback, lastHead: Long) {
        seams.mainAfter(WATCH_MILLIS) {
            if (playback !== current) return@mainAfter
            heard(current)
            if (playback !== current) return@mainAfter
            if (isPaused) {
                watch(current, lastHead)
                return@mainAfter
            }
            val now = seams.now()
            val head = current.head()
            val queued = current.hasQueuedAudio(head)
            if (head != lastHead || !queued || !stallAnchored) {
                stallSince = now
                stallAnchored = queued
            }
            if (stallAnchored && now - stallSince >= STALL_MILLIS) {
                current.markDead()
                restartAfterDeadTrack(current)
            } else {
                watch(current, head)
            }
        }
    }

    private fun restartAfterDeadTrack(current: Playback) {
        if (playback !== current || !isSpeaking) return
        current.blockAt(current.head())?.takeIf { it > currentBlock }?.let { currentBlock = it }
        val cut = current.recordingOffset(currentBlock)
        deadRestarts += 1
        if (deadRestarts > MAX_DEAD_RESTARTS) {
            failed(current, "the audio output stopped")
            return
        }
        restartAt(cut)
    }

    private fun failed(current: Playback, message: String) {
        if (playback !== current) return
        stop()
        onFailure?.invoke(message)
    }

    private fun heard(current: Playback) {
        if (playback !== current) return
        val block = current.blockAt(current.head())
        if (block != null && block != currentBlock) {
            currentBlock = block
            reportProgress()
        }
        settleIfDone(current)
    }

    private fun firstAudio(current: Playback, waited: Long) {
        if (playback !== current || answerHeard) return
        answerHeard = true
        onFirstAudio?.invoke(waited)
    }

    private fun reportProgress() {
        if (blocks.isEmpty()) return
        onProgress?.invoke(currentBlock.toDouble() / blocks.size)
    }

    private fun settleIfDone(current: Playback) {
        if (playback !== current || !isSpeaking || !current.playedThrough()) return
        isSpeaking = false
        isPaused = false
        playback = null
        deadRestarts = 0
        if (!seams.work { current.release() }) current.release()
        val progressed = onProgress
        val finished = onFinished
        progressed?.invoke(1.0)
        finished?.invoke()
    }

    private inner class Playback(rate: Float, private val recorder: TalkRecorder?, private val begun: TalkRecorder.Begun?) {
        private val lock = ReentrantLock()
        private val room = lock.newCondition()
        private val askedAt = seams.now()
        private val starts = mutableListOf<Pair<Long, Int>>()
        private val recordedBefore = begun?.recorded ?: 0L
        private var written = 0L
        private var total = -1L
        private var started = false
        private var paused = false
        private var firstReported = false
        private var released = false

        @Volatile
        var cancelled = false
            private set

        @Volatile
        var dead = false
            private set

        @Volatile
        var refused: Int? = null
            private set

        val ended: Boolean get() = cancelled || dead || refused != null

        private val track: Track = seams.track(output) { heard(this) }

        init {
            applyRate(rate)
        }

        fun applyRate(rate: Float) {
            lock.withLock { if (!released) runCatching { track.setSpeed(rate) } }
        }

        fun head(): Long = lock.withLock { if (released) 0L else runCatching { track.head() }.getOrDefault(0L) }

        fun hasQueuedAudio(head: Long): Boolean = lock.withLock { started && !paused && head < written }

        fun write(pcm: FloatArray, block: Int): Boolean {
            lock.withLock {
                if (ended) return false
                if (starts.lastOrNull()?.second != block) starts += written to block
            }
            seams.beforeRecording()
            begun?.let { recorder?.write(pcm, it.generation) }
            return push(pcm)
        }

        private fun push(pcm: FloatArray): Boolean {
            var offset = 0
            while (offset < pcm.size) {
                val count = lock.withLock {
                    if (ended || released) return false
                    track.write(pcm, offset, pcm.size - offset)
                }
                if (count == DEAD_OBJECT) {
                    markDead()
                    return false
                }
                if (count < 0) {
                    lock.withLock {
                        refused = count
                        room.signalAll()
                    }
                    return false
                }
                offset += count
                lock.withLock {
                    if (!firstReported && count > 0) {
                        firstReported = true
                        val waited = seams.now() - askedAt
                        seams.main { firstAudio(this, waited) }
                    }
                    written += count
                    if (!started && !paused && written >= PREROLL_FRAMES) startLocked()
                    if (ended) return false
                    if (offset < pcm.size) room.await(WAIT_MILLIS, TimeUnit.MILLISECONDS)
                }
            }
            return true
        }

        fun finishWriting(): Boolean {
            val end = lock.withLock { written }
            if (!push(FloatArray(PAD_FRAMES))) return false
            val unprimed = lock.withLock { if (released) 0L else runCatching { track.startThresholdFrames() }.getOrDefault(0L) - written }
            if (unprimed > 0 && !push(FloatArray(unprimed.coerceAtMost(Int.MAX_VALUE.toLong()).toInt()))) return false
            lock.withLock {
                total = end
                if (!started && !paused) startLocked()
                if (!released && total > 0) track.setMarker(total)
            }
            return true
        }

        fun playedThrough(): Boolean = lock.withLock {
            total == 0L || (total > 0 && !released && runCatching { track.head() }.getOrDefault(0L) >= total)
        }

        fun blockAt(head: Long): Int? = lock.withLock { starts.lastOrNull { it.first <= head }?.second }

        fun recordingOffset(block: Int): Long? = lock.withLock { starts.firstOrNull { it.second == block }?.first }?.let { recordedBefore + it }

        fun pause() {
            lock.withLock {
                paused = true
                if (started && !released) runCatching { track.pause() }
            }
        }

        fun resume(): Boolean = lock.withLock {
            paused = false
            room.signalAll()
            if (released) return@withLock true
            runCatching {
                if (started) track.play() else if (written >= PREROLL_FRAMES || total >= 0) startLocked()
            }.isSuccess
        }

        fun markDead() {
            lock.withLock {
                dead = true
                room.signalAll()
            }
        }

        fun cancel() {
            lock.withLock {
                cancelled = true
                if (!released) {
                    runCatching { track.pause() }
                    runCatching { track.flush() }
                }
                room.signalAll()
            }
        }

        fun release() {
            lock.withLock {
                if (released) return
                released = true
                cancelled = true
                runCatching { track.release() }
                room.signalAll()
            }
        }

        private fun startLocked() {
            if (released) return
            track.play()
            started = true
        }
    }

    companion object {
        const val SAMPLE_RATE = Phonon.SAMPLE_RATE
        const val PREROLL_FRAMES = SAMPLE_RATE / 10
        const val MIN_RATE = 0.5f
        const val MAX_RATE = 2f
        const val DEFAULT_VOICE = "Harper"
        const val WARM_UP_TEXT = "Ready."
        internal const val PAD_FRAMES = SAMPLE_RATE / 4
        internal const val WATCH_MILLIS = 1_000L
        internal const val STALL_MILLIS = 3_000L
        internal const val MAX_DEAD_RESTARTS = 2
        internal const val DEAD_OBJECT = AudioTrack.ERROR_DEAD_OBJECT
        internal const val PROGRESS_FRAMES = SAMPLE_RATE / 10
        internal const val BUFFER_FRAMES = SAMPLE_RATE / 2
        private const val WAIT_MILLIS = 20L

        fun load(models: File, voice: String?, warmUp: Boolean = true, threads: Int = Phonon.DEFAULT_THREADS, done: (Result<TalkSpeaker>) -> Unit) {
            val seams = AndroidSeams()
            val queued = seams.work {
                val loaded = runCatching {
                    val tts = Phonon.load(models, threads = threads)
                    try {
                        val chosen = TalkVoiceFolder.voiceName(voice)?.takeIf { it in tts.voices } ?: DEFAULT_VOICE
                        tts.setVoice(chosen)
                        if (warmUp) tts.speak(WARM_UP_TEXT) { true }
                        tts to chosen
                    } catch (failure: Throwable) {
                        tts.close()
                        throw failure
                    }
                }
                seams.main {
                    val result = loaded.map { (tts, chosen) -> TalkSpeaker(PhononEngine(tts), seams, chosen) }
                    if (result.isFailure) seams.stopWork()
                    done(result)
                }
            }
            if (!queued) done(Result.failure(IllegalStateException("Talk to Me couldn't start its worker")))
        }
    }
}
