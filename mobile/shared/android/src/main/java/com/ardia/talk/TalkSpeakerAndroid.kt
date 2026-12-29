package com.ardia.talk

import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTrack
import android.media.PlaybackParams
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.Process
import android.os.SystemClock
import java.util.concurrent.Executors
import java.util.concurrent.RejectedExecutionException

internal class AudioTrackOutput(output: TalkSpeaker.Output, onHead: () -> Unit, main: Handler) : TalkSpeaker.Track {
    private val track = AudioTrack.Builder()
        .setAudioAttributes(AudioAttributes.Builder().setUsage(if (output == TalkSpeaker.Output.Earpiece) AudioAttributes.USAGE_VOICE_COMMUNICATION else AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build())
        .setAudioFormat(AudioFormat.Builder().setEncoding(AudioFormat.ENCODING_PCM_FLOAT).setSampleRate(TalkSpeaker.SAMPLE_RATE).setChannelMask(AudioFormat.CHANNEL_OUT_MONO).build())
        .setTransferMode(AudioTrack.MODE_STREAM)
        .setBufferSizeInBytes(maxOf(AudioTrack.getMinBufferSize(TalkSpeaker.SAMPLE_RATE, AudioFormat.CHANNEL_OUT_MONO, AudioFormat.ENCODING_PCM_FLOAT) * (TalkSpeaker.MAX_RATE.toInt() + 1), TalkSpeaker.BUFFER_FRAMES * 4))
        .build()

    init {
        if (track.state != AudioTrack.STATE_INITIALIZED) {
            track.release()
            throw IllegalStateException("the audio track didn't initialise")
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) track.setStartThresholdInFrames(TalkSpeaker.PREROLL_FRAMES)
        track.setPositionNotificationPeriod(TalkSpeaker.PROGRESS_FRAMES)
        track.setPlaybackPositionUpdateListener(object : AudioTrack.OnPlaybackPositionUpdateListener {
            override fun onMarkerReached(track: AudioTrack) = onHead()
            override fun onPeriodicNotification(track: AudioTrack) = onHead()
        }, main)
    }

    override fun write(pcm: FloatArray, offset: Int, count: Int): Int = track.write(pcm, offset, count, AudioTrack.WRITE_NON_BLOCKING)
    override fun play() = track.play()
    override fun pause() = track.pause()
    override fun flush() = track.flush()
    override fun head(): Long = track.playbackHeadPosition.toLong() and 0xffffffffL
    override fun setSpeed(rate: Float) {
        track.playbackParams = PlaybackParams().setSpeed(rate).setPitch(1f)
    }
    override fun setMarker(frames: Long) {
        track.setNotificationMarkerPosition(frames.coerceAtMost(Int.MAX_VALUE.toLong()).toInt())
    }
    override fun release() {
        track.setPlaybackPositionUpdateListener(null)
        track.release()
    }
    override fun startThresholdFrames(): Long =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) TalkSpeaker.PREROLL_FRAMES.toLong() else track.bufferSizeInFrames.toLong()
}

internal class PhononEngine(private val tts: Phonon) : TalkSpeaker.Engine {
    override val voices: List<String> get() = tts.voices
    override fun setVoice(name: String) = tts.setVoice(name)
    override fun speak(text: String, onAudio: (FloatArray) -> Boolean) {
        tts.speak(text, onAudio)
    }
    override fun close() = tts.close()
}

internal class AndroidSeams : TalkSpeaker.Seams {
    private val handler = Handler(Looper.getMainLooper())
    private val worker = Executors.newSingleThreadExecutor { Thread(it, "talk-speaker") }

    override fun track(output: TalkSpeaker.Output, onHead: () -> Unit): TalkSpeaker.Track = AudioTrackOutput(output, onHead, handler)
    override fun work(task: () -> Unit): Boolean =
        try {
            worker.execute(task)
            true
        } catch (_: RejectedExecutionException) {
            false
        }
    override fun stopWork() = worker.shutdown()
    override fun main(task: () -> Unit) {
        handler.post(task)
    }
    override fun mainAfter(millis: Long, task: () -> Unit) {
        handler.postDelayed(task, millis)
    }
    override fun now(): Long = SystemClock.elapsedRealtime()
    override fun audioPriority() = Process.setThreadPriority(Process.THREAD_PRIORITY_AUDIO)
}
