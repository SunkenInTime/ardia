package com.ardia.browser

import android.view.View
import android.webkit.WebView

internal fun WebViewPage.holdWindow(held: Boolean) {
    (webViewOrNull as? PageMediaWebView)?.holdsWindowVisible = held
    mutableFullscreen.value?.held = held
}

internal fun heldFullscreenVideo(web: WebView?, view: View, playback: FullscreenPlayback?, onExit: () -> Unit): FullscreenVideo =
    FullscreenVideo(view, playback, endsWhenTyping = (web as? PageMediaWebView)?.noPersonalizedLearning == true, onExit).also { it.held = (web as? PageMediaWebView)?.holdsWindowVisible == true }

internal class PageMediaFullscreenPlayback(private val media: PageMedia, private val pageTitle: () -> String) : FullscreenPlayback {
    override fun clock(): VideoClock? = media.videoClock()?.let { clock -> if (clock.title.isBlank()) clock.copy(title = pageTitle()) else clock }

    override fun seek(seconds: Double): Boolean = media.fullscreenCommand("seek", seconds)

    override fun skip(seconds: Double): Boolean = media.fullscreenCommand("skip", seconds)

    override fun play(): Boolean = media.fullscreenCommand("play", null)

    override fun pause(): Boolean = media.fullscreenCommand("pause", null)

    override fun setRate(rate: Double): Boolean = media.fullscreenCommand("rate", rate)
}
