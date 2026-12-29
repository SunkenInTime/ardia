package com.ardia.talk

import androidx.annotation.Keep
import java.io.File
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock

class Phonon private constructor(private var engine: Long) : AutoCloseable {
    data class Spoken(val frames: Long, val samples: Long, val firstAudioMillis: Double, val totalMillis: Double, val stopped: Boolean)

    @Keep
    fun interface Sink {
        @Keep
        fun onAudio(pcm: FloatArray): Boolean
    }

    private val lock = ReentrantLock()

    @Volatile
    private var closing = false
    private var closeAfterSpeaking = false

    val voices: List<String> = lock.withLock { names(nativeVoices(engine)) }

    val isClosed: Boolean get() = closing

    fun setVoice(name: String) = lock.withLock {
        check(!closing) { "Phonon is closed" }
        nativeSetVoice(engine, plain(name))
    }

    fun speak(text: String, onAudio: (FloatArray) -> Boolean): Spoken = lock.withLock {
        check(!closing) { "Phonon is closed" }
        check(lock.holdCount == 1) { "Phonon can't speak from inside its own audio callback" }
        try {
            val sink = Sink { pcm -> !closing && onAudio(pcm) }
            val values = nativeSpeak(engine, plain(text), sink)
            Spoken(values[0].toLong(), values[1].toLong(), values[2], values[3], values[4] != 0.0)
        } finally {
            if (closeAfterSpeaking) release()
        }
    }

    override fun close() {
        closing = true
        if (lock.isHeldByCurrentThread) {
            closeAfterSpeaking = true
            return
        }
        lock.withLock { release() }
    }

    private fun release() {
        val held = engine
        engine = 0
        closeAfterSpeaking = false
        if (held != 0L) nativeFree(held)
    }

    companion object {
        const val SAMPLE_RATE = 24_000
        const val DEFAULT_THREADS = 2

        private val loadProblem: String? by lazy {
            runCatching { System.loadLibrary("ardiatalk") }.exceptionOrNull()?.let { return@lazy "libardiatalk.so did not load: ${it.message}" }
            nativeProblem()
        }

        val problem: String? get() = loadProblem

        fun load(models: File, language: String = "en", threads: Int = DEFAULT_THREADS): Phonon {
            loadProblem?.let { throw IllegalStateException(it) }
            val engine = nativeLoad(plain(models.path), plain(language), threads)
            return try {
                Phonon(engine)
            } catch (failure: Throwable) {
                nativeFree(engine)
                throw failure
            }
        }

        internal fun plain(text: String): ByteArray = text.replace('\u0000', ' ').toByteArray(Charsets.UTF_8)

        internal fun names(block: ByteArray?): List<String> =
            block?.toString(Charsets.UTF_8)?.split('\u0000')?.filter { it.isNotEmpty() } ?: emptyList()

        @JvmStatic
        private external fun nativeProblem(): String?

        @JvmStatic
        private external fun nativeLoad(dir: ByteArray, language: ByteArray, threads: Int): Long

        @JvmStatic
        private external fun nativeVoices(engine: Long): ByteArray?

        @JvmStatic
        private external fun nativeSetVoice(engine: Long, name: ByteArray)

        @JvmStatic
        private external fun nativeSpeak(engine: Long, text: ByteArray, sink: Sink): DoubleArray

        @JvmStatic
        private external fun nativeFree(engine: Long)
    }
}
