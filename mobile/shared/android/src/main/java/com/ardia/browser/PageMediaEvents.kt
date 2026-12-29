package com.ardia.browser

class PageMediaEvents<E : Any>(private val intervalMs: Long = INTERVAL_MS) {
    private var lastSent = Long.MIN_VALUE / 2
    private var pending: E? = null

    val dueAt: Long? get() = if (pending == null) null else lastSent + intervalMs

    fun offer(event: E, now: Long): E? {
        if (pending == null && now - lastSent >= intervalMs) {
            lastSent = now
            return event
        }
        pending = event
        return null
    }

    fun due(now: Long): E? {
        val event = pending ?: return null
        if (now < lastSent + intervalMs) return null
        pending = null
        lastSent = now
        return event
    }

    fun clear() {
        pending = null
    }

    companion object {
        const val INTERVAL_MS = 100L
        const val MOST_PER_SECOND = (1_000 / INTERVAL_MS).toInt()
    }
}
