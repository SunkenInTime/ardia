package com.ardia.android.browse

import kotlinx.coroutines.withTimeoutOrNull

internal class ExitClear(
    private val enabled: () -> Boolean,
    private val pending: () -> Boolean,
    private val mark: (Boolean) -> Unit,
    private val clear: suspend (stillWanted: () -> Boolean) -> Boolean,
) {
    private var visits = 0

    fun becameActive() {
        visits += 1
        if (enabled()) markAs(true)
    }

    suspend fun left(): Boolean {
        if (!enabled()) return false
        markAs(true)
        val visit = visits
        val cleared = clear { visit == visits }
        if (cleared && visit == visits) markAs(false)
        return cleared
    }

    suspend fun launched() {
        if (enabled() && pending() && withTimeoutOrNull(LONGEST_LAUNCH_MILLIS) { clear { true } } == true) markAs(false)
    }

    fun changed(on: Boolean) = markAs(on)

    private fun markAs(next: Boolean) {
        if (pending() != next) mark(next)
    }

    companion object {
        const val LONGEST_LAUNCH_MILLIS = 5_000L
    }
}
