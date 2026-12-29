package com.ardia.browser

internal class PageMediaSessionCommands(private val page: (String) -> WebViewPage?) {
    fun checked(shown: PageMediaShown, name: String, completed: (Boolean) -> Unit): Boolean {
        val media = page(shown.pageId)?.media ?: run { completed(false); return false }
        return media.systemCommand(name, shown.playback, shown.frame, completed)
    }

    fun command(shown: PageMediaShown, name: String, seconds: Double?): Boolean =
        page(shown.pageId)?.media?.command(name, seconds, shown.playback, shown.frame) == true
}
