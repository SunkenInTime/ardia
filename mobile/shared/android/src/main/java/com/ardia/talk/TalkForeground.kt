package com.ardia.talk

import java.util.concurrent.CopyOnWriteArrayList

class TalkForeground {
    interface Listener {
        fun left()
        fun came()
    }

    private var started = 0
    private val listeners = CopyOnWriteArrayList<Listener>()

    fun listen(listener: Listener) {
        listeners += listener
    }

    fun started() {
        started += 1
        if (started == 1) listeners.forEach { it.came() }
    }

    fun stopped() {
        if (started > 0) started -= 1
        if (started == 0) listeners.forEach { it.left() }
    }
}
