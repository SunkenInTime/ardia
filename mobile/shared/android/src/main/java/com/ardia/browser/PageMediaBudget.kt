package com.ardia.browser

class PageMediaBudget<R : Any>(
    private val holdsMedia: (R) -> Boolean,
    private val isTop: (R) -> Boolean = { false },
    private val perMediaFrame: Int = PER_MEDIA_FRAME,
    sharedByIdleFrames: Int = SHARED_BY_IDLE_FRAMES,
    firstReports: Int = FIRST_REPORTS,
    askedReplies: Int = ASKED_REPLIES,
    private val mediaSlots: Int = PageMediaFrames.REPORTING_FRAMES,
) {
    private class Window(val limit: Int) {
        val times = ArrayDeque<Long>()

        fun allows(now: Long): Boolean {
            if (!hasRoom(now)) return false
            times.addLast(now)
            return true
        }

        fun hasRoom(now: Long): Boolean {
            while (times.isNotEmpty() && now - times.first() >= WINDOW_MS) times.removeFirst()
            return times.size < limit
        }

        fun quietSince(now: Long): Boolean = times.isEmpty() || now - times.last() >= WINDOW_MS

        fun freeAt(now: Long): Long = if (hasRoom(now)) now else maxOf(now, times.first() + WINDOW_MS)
    }

    internal class Joins<R : Any>(private val perFrame: Int, perPage: Int) {
        private val page = Window(perPage)
        private val frames = mutableMapOf<R, Window>()

        fun allows(sender: R, now: Long): Boolean {
            if (!page.hasRoom(now)) return false
            val frame = frames.getOrPut(sender) {
                frames.entries.removeAll { it.value.quietSince(now) }
                Window(perFrame)
            }
            return frame.allows(now) && page.allows(now)
        }

        fun clear() {
            page.times.clear()
            frames.clear()
        }
    }

    private val slots = LinkedHashMap<R, Window>()
    private val top = Window(perMediaFrame)
    private val shared = Window(sharedByIdleFrames)
    private val firsts = Window(firstReports)
    private val asks = Window(askedReplies)
    private val replies = Window(askedReplies)
    private val tickets = LinkedHashMap<R, Long>()

    fun allows(sender: R, firstReport: Boolean, now: Long): Boolean {
        if (isTop(sender)) return top.allows(now)
        if (holdsMedia(sender)) return window(sender, now).allows(now)
        if (!firstReport) return shared.allows(now)
        val ticket = tickets.remove(sender)
        if (ticket != null && now < ticket && replies.allows(now)) return true
        return firsts.allows(now)
    }

    fun freeAt(sender: R, now: Long): Long = if (isTop(sender)) top.freeAt(now) else if (holdsMedia(sender)) window(sender, now).freeAt(now) else shared.freeAt(now)

    fun askFreeAt(now: Long): Long = asks.freeAt(now)

    fun ask(sender: R, now: Long): Boolean {
        tickets.entries.removeAll { it.value <= now }
        if (!asks.allows(now)) return false
        tickets[sender] = now + WINDOW_MS
        return true
    }

    private fun window(sender: R, now: Long): Window {
        slots[sender]?.let { return it }
        if (slots.size >= mediaSlots) {
            val cold = slots.entries.firstOrNull { !holdsMedia(it.key) && it.value.quietSince(now) }
                ?: slots.entries.firstOrNull { it.value.quietSince(now) }
                ?: return shared
            slots.remove(cold.key)
        }
        return Window(perMediaFrame).also { slots[sender] = it }
    }

    companion object {
        const val WINDOW_MS = 1_000L
        const val PER_MEDIA_FRAME = 20
        const val SHARED_BY_IDLE_FRAMES = 20
        const val FIRST_REPORTS = 10
        const val ASKED_REPLIES = 2
        const val MOST_PER_SECOND = PER_MEDIA_FRAME * (PageMediaFrames.REPORTING_FRAMES + 1) + SHARED_BY_IDLE_FRAMES + FIRST_REPORTS + ASKED_REPLIES
    }
}
