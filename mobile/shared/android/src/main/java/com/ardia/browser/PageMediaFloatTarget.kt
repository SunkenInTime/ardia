package com.ardia.browser

class PageMediaFloatTarget {
    data class Selection(val pageId: String, val frame: String, val element: Int, val playback: Int, val generation: Int)

    var generation = 0
        private set
    private var selected: Selection? = null
    private var closing: Selection? = null
    private var ready = false

    fun enter(payload: Map<String, Any?>?) {
        generation = if (generation >= Int.MAX_VALUE - 1) 1 else generation + 1
        selected = payload?.let(::read)
        ready = selected != null
    }

    fun update(payload: Map<String, Any?>) {
        val current = selected ?: return
        if (payload["pageId"] != current.pageId) return
        if (payload["frame"] != current.frame || PageMediaMessage.exactCount(payload["element"]) != current.element) {
            if (payload["hasVideo"] == true && payload["isFullscreen"] == true) retire(current)
            return
        }
        val next = read(payload)
        ready = next != null
        if (next != null) selected = next
    }

    fun command(pageId: String, generation: Int): Selection? = selected?.takeIf { ready && it.pageId == pageId && generation == it.generation }

    fun deferClose(pageId: String) {
        val current = selected?.takeIf { it.pageId == pageId } ?: return
        closing = current
        retire(current)
    }

    fun consumeClose(pageId: String): Selection? {
        val current = closing?.takeIf { it.pageId == pageId } ?: return null
        closing = null
        return current
    }

    fun retire(target: Selection) {
        if (selected == target) { selected = null; ready = false }
    }

    fun clear(pageId: String? = null) {
        if (pageId == null || selected?.pageId == pageId) { selected = null; ready = false }
        if (pageId == null || closing?.pageId == pageId) closing = null
    }

    private fun read(payload: Map<String, Any?>): Selection? {
        if (payload["hasVideo"] != true || payload["isFullscreen"] != true || payload["state"] !in setOf("playing", "paused")) return null
        val pageId = payload["pageId"] as? String ?: return null
        val frame = PageMediaMessage.token(payload["frame"]) ?: return null
        val element = PageMediaMessage.exactCount(payload["element"])
        val playback = PageMediaMessage.exactCount(payload["playback"])
        if (element == 0 || playback == 0) return null
        return Selection(pageId, frame, element, playback, generation)
    }
}
