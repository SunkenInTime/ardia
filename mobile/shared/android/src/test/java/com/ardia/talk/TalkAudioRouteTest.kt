package com.ardia.talk

import com.ardia.research.ListeningOutput
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class TalkAudioRouteTest {
    private class Port : TalkAudioRoute.Port {
        val requests = mutableListOf<ListeningOutput>()
        var abandoned = 0
        var refuseFocus = false
        var hasEarpiece = true
        var inCall = false
        var unplugWatch = false
        var focusListener: ((TalkAudioRoute.FocusChange) -> Unit)? = null

        override fun requestFocus(output: ListeningOutput, onChange: (TalkAudioRoute.FocusChange) -> Unit): Boolean {
            requests += output
            if (refuseFocus) return false
            focusListener = onChange
            return true
        }
        override fun abandonFocus() {
            abandoned++
            focusListener = null
        }
        override fun toEarpiece(): Boolean {
            inCall = true
            return hasEarpiece
        }
        override fun leaveCommunication() {
            inCall = false
        }
        override fun watchUnplugging(on: Boolean) {
            unplugWatch = on
        }
    }

    private val port = Port()
    private var interruptions = 0
    private val route = TalkAudioRoute(port) { interruptions++ }

    @Test
    fun aRefusedFocusLeavesNothingHeldSoTheNextRouteAsksAgain() {
        assertTrue(route.route(ListeningOutput.Speaker))
        port.refuseFocus = true
        assertFalse(route.route(ListeningOutput.Earpiece))
        assertNull("a refused route holds no output", route.routed)
        assertFalse(route.holdsFocus)
        port.refuseFocus = false
        assertTrue(route.route(ListeningOutput.Speaker))
        assertEquals("out loud asks for focus again instead of playing without it", listOf(ListeningOutput.Speaker, ListeningOutput.Earpiece, ListeningOutput.Speaker), port.requests)
        assertTrue(route.holdsFocus)
    }

    @Test
    fun aRefusedSwitchFromTheEarLeavesTheCallModeAndTheUnplugWatchBehind() {
        assertTrue(route.route(ListeningOutput.Earpiece))
        port.refuseFocus = true
        assertFalse(route.route(ListeningOutput.Speaker))
        assertFalse("the call mode and the communication device are given back", port.inCall)
        assertFalse(port.unplugWatch)
        assertFalse(route.holdsFocus)
        assertNull(route.routed)
        port.refuseFocus = false
        assertTrue(route.route(ListeningOutput.Earpiece))
        assertEquals("the ear asks for focus again", 3, port.requests.size)
    }

    @Test
    fun aPhoneWithoutAnEarpieceGetsEverythingBackAndHoldsNothing() {
        port.hasEarpiece = false
        assertFalse(route.route(ListeningOutput.Earpiece))
        assertFalse(port.inCall)
        assertFalse(route.holdsFocus)
        assertEquals(1, port.abandoned)
        assertFalse(port.unplugWatch)
    }

    @Test
    fun anyLossOfFocusPausesItEvenOneThatWouldOnlyDuck() {
        route.route(ListeningOutput.Speaker)
        for (change in listOf(TalkAudioRoute.FocusChange.LossTransientCanDuck, TalkAudioRoute.FocusChange.LossTransient, TalkAudioRoute.FocusChange.Loss)) {
            port.focusListener?.invoke(change)
        }
        assertEquals(3, interruptions)
        port.focusListener?.invoke(TalkAudioRoute.FocusChange.Gain)
        assertEquals("getting focus back never resumes it", 3, interruptions)
    }

    @Test
    fun theEarpieceAndOutLoudHoldTheirOwnFocusAndReleaseLeavesTheCallMode() {
        assertTrue(route.route(ListeningOutput.Earpiece))
        assertTrue(port.inCall)
        assertTrue(port.unplugWatch)
        assertTrue(route.route(ListeningOutput.Earpiece))
        assertEquals("the same output keeps its focus", 1, port.requests.size)
        assertTrue(route.route(ListeningOutput.Speaker))
        assertFalse(port.inCall)
        assertEquals(1, port.abandoned)
        route.release()
        assertFalse(port.inCall)
        assertFalse(port.unplugWatch)
        assertFalse(route.holdsFocus)
        assertNull(route.routed)
        assertEquals(2, port.abandoned)
        route.release()
        assertEquals("releasing twice abandons once", 2, port.abandoned)
    }
}
