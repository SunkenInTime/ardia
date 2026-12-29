package com.ardia.browser

import java.util.concurrent.atomic.AtomicInteger

internal object WebViewTimerHolds {
    private val count = AtomicInteger()

    @Volatile
    var changed: (() -> Unit)? = null

    val held: Boolean get() = count.get() > 0

    fun hold() {
        if (count.incrementAndGet() == 1) changed?.invoke()
    }

    fun release() {
        val left = count.updateAndGet { if (it > 0) it - 1 else 0 }
        if (left == 0) changed?.invoke()
    }
}
