package com.ardia.browser

import android.os.Handler
import android.os.SystemClock

internal class PageSoundWatch(
    private val handler: Handler,
    private val pages: () -> Collection<WebViewPage>,
    private val devicePlays: () -> Boolean,
    private val keepingAlive: () -> Boolean,
    private val changed: () -> Unit,
) {
    var onKeptPlaying: (() -> Unit)? = null

    private val hold = SoundHold(SystemClock::elapsedRealtime)
    private val pagesSounding: Boolean get() = pages().any { it.isSounding }
    private val graceEnded = Runnable { soundChanged() }
    private var watching = false
    private val check = object : Runnable {
        override fun run() {
            for (page in pages()) page.forgetSilentSound()
            soundChanged()
            watching = pagesSounding || hold.state != SoundHold.State.Down
            if (watching) handler.postDelayed(this, CHECK_MILLIS)
        }
    }
    private val checkKeptPlaying = Runnable {
        soundChanged()
        val heard = keepingAlive() && hold.state == SoundHold.State.Heard
        if (heard && pages().none { it.isPrivate && it.isLive }) onKeptPlaying?.invoke()
    }

    val state: SoundHold.State get() = hold.state

    fun soundingPages(): List<PageMediaSoundingPage> = pages().filter { it.isSounding }.map { PageMediaSoundingPage(it.id, it.isPrivate) }

    fun cameBack() {
        handler.removeCallbacks(checkKeptPlaying)
        for (page in pages()) page.forgetSilentSound()
    }

    fun left() {
        handler.removeCallbacks(checkKeptPlaying)
        if (pagesSounding) handler.postDelayed(checkKeptPlaying, KEPT_PLAYING_CHECK_MILLIS)
    }

    fun pause() {
        for (page in pages()) page.pauseSound()
    }

    fun soundChanged() {
        if (pagesSounding && !watching) {
            watching = true
            handler.postDelayed(check, CHECK_MILLIS)
        }
        handler.removeCallbacks(graceEnded)
        if (hold.update(pagesSounding, devicePlays()) == SoundHold.State.Lingering) handler.postDelayed(graceEnded, hold.lingerLeft)
        changed()
    }

    companion object {
        private const val CHECK_MILLIS = 10_000L
        private const val KEPT_PLAYING_CHECK_MILLIS = 5_000L
    }
}
