package com.ardia.talk

import com.ardia.research.ListeningOutput

class TalkAudioRoute(private val port: Port, private val onInterrupted: () -> Unit) {
    enum class FocusChange { Gain, Loss, LossTransient, LossTransientCanDuck }

    interface Port {
        fun requestFocus(output: ListeningOutput, onChange: (FocusChange) -> Unit): Boolean
        fun abandonFocus()
        fun toEarpiece(): Boolean
        fun leaveCommunication()
        fun watchUnplugging(on: Boolean)
    }

    var routed: ListeningOutput? = null
        private set
    var holdsFocus = false
        private set

    fun route(output: ListeningOutput): Boolean {
        if (routed != output) {
            dropFocus()
            val granted = port.requestFocus(output) { change ->
                if (change != FocusChange.Gain) onInterrupted()
            }
            if (!granted) {
                release()
                return false
            }
            holdsFocus = true
        }
        val reached = if (output == ListeningOutput.Earpiece) port.toEarpiece() else true.also { port.leaveCommunication() }
        if (!reached) {
            release()
            return false
        }
        routed = output
        port.watchUnplugging(true)
        return true
    }

    fun release() {
        port.leaveCommunication()
        dropFocus()
        port.watchUnplugging(false)
        routed = null
    }

    private fun dropFocus() {
        if (holdsFocus) port.abandonFocus()
        holdsFocus = false
        routed = null
    }
}
