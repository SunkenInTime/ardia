package com.ardia.browser

internal class SoundHold(private val now: () -> Long) {
    enum class State { Heard, Lingering, Down }

    private var heard = false
    private var lostAt: Long? = null

    val state: State
        get() = when {
            heard -> State.Heard
            lostAt != null -> State.Lingering
            else -> State.Down
        }

    val lingerLeft: Long get() = lostAt?.let { (it + GRACE_MILLIS - now()).coerceAtLeast(0) } ?: 0

    fun update(pagesReport: Boolean, deviceListsPlayer: Boolean): State {
        if (pagesReport && deviceListsPlayer) {
            heard = true
            lostAt = null
            return state
        }
        if (heard) lostAt = now()
        heard = false
        if (lingerLeft <= 0) lostAt = null
        return state
    }

    companion object {
        const val GRACE_MILLIS = 30_000L
    }
}
