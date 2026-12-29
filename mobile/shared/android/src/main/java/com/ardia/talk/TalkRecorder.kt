package com.ardia.talk

import java.io.IOException
import java.io.RandomAccessFile
import java.nio.ByteBuffer
import java.nio.ByteOrder

internal class TalkRecorder private constructor(file: RandomAccessFile) {
    private val lock = Any()
    private var out: RandomAccessFile? = file.apply {
        setLength(0)
        write(ByteArray(WAV_HEADER))
    }
    private var samples = 0L
    private var failure: IOException? = null
    private var generation = 0L

    class Begun(val generation: Long, val recorded: Long)

    fun begin(cutTo: Long?): Begun =
        synchronized(lock) {
            if (cutTo != null) cut(cutTo)
            generation += 1
            Begun(generation, samples)
        }

    fun write(pcm: FloatArray, from: Long) {
        synchronized(lock) {
            if (from != generation) return
            val target = out ?: return
            val bytes = ByteBuffer.allocate(pcm.size * 2).order(ByteOrder.LITTLE_ENDIAN)
            for (sample in pcm) bytes.putShort((sample.coerceIn(-1f, 1f) * 32767f).toInt().toShort())
            try {
                target.write(bytes.array())
                samples += pcm.size
            } catch (error: IOException) {
                failure = error
                out = null
                runCatching { target.close() }
            }
        }
    }

    private fun cut(sample: Long) {
        val target = out ?: return
        if (sample < 0 || sample >= samples) return
        try {
            target.setLength(WAV_HEADER + sample * 2)
            target.seek(WAV_HEADER + sample * 2)
            samples = sample
        } catch (error: IOException) {
            failure = error
            out = null
            runCatching { target.close() }
        }
    }

    fun finish(): Result<Unit> {
        synchronized(lock) {
            failure?.let { return Result.failure(it) }
            val target = out ?: return Result.success(Unit)
            out = null
            return finishWriting(target)
        }
    }

    private fun finishWriting(target: RandomAccessFile): Result<Unit> =
        runCatching {
            target.use {
                val data = (samples * 2).coerceAtMost(Int.MAX_VALUE.toLong() - 36).toInt()
                val header = ByteBuffer.allocate(WAV_HEADER).order(ByteOrder.LITTLE_ENDIAN)
                    .put("RIFF".toByteArray()).putInt(36 + data).put("WAVEfmt ".toByteArray()).putInt(16)
                    .putShort(1).putShort(1).putInt(TalkSpeaker.SAMPLE_RATE).putInt(TalkSpeaker.SAMPLE_RATE * 2).putShort(2).putShort(16)
                    .put("data".toByteArray()).putInt(data)
                it.seek(0)
                it.write(header.array())
            }
        }

    companion object {
        private const val WAV_HEADER = 44

        fun open(file: RandomAccessFile): TalkRecorder =
            try {
                TalkRecorder(file)
            } catch (failure: Exception) {
                runCatching { file.close() }
                throw failure
            }
    }
}
