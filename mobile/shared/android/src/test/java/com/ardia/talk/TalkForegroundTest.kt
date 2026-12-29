package com.ardia.talk

import org.junit.Assert.assertEquals
import org.junit.Test

class TalkForegroundTest {
    private val events = mutableListOf<String>()
    private val listener = object : TalkForeground.Listener {
        override fun left() {
            events += "left"
        }

        override fun came() {
            events += "came"
        }
    }
    private val foreground = TalkForeground().apply { listen(listener) }

    @Test
    fun theAppLeavesOnlyWhenItsLastActivityStops() {
        foreground.started()
        foreground.started()
        foreground.stopped()
        assertEquals(listOf("came"), events)
        foreground.stopped()
        assertEquals(listOf("came", "left"), events)
    }

    @Test
    fun anActivityThatStartedBeforeTheCountBeganStillCountsWhenItStops() {
        foreground.stopped()
        assertEquals(listOf("left"), events)
        foreground.started()
        assertEquals(listOf("left", "came"), events)
    }

    @Test
    fun aRotationThatStartsTheNewActivityBeforeStoppingTheOldOneNeverLeaves() {
        foreground.started()
        foreground.started()
        foreground.stopped()
        foreground.started()
        foreground.stopped()
        assertEquals(listOf("came"), events)
    }

    @Test
    fun activitiesStartedBeforeTalkToMeListensKeepArdiaInFrontWhileOthersComeAndGo() {
        val fromAppStart = TalkForeground()
        fromAppStart.started()
        fromAppStart.listen(listener)
        fromAppStart.started()
        fromAppStart.stopped()
        assertEquals("a sheet over the browser came and went", emptyList<String>(), events)
        fromAppStart.started()
        fromAppStart.stopped()
        fromAppStart.started()
        fromAppStart.stopped()
        assertEquals("the browser was covered and came back", emptyList<String>(), events)
        fromAppStart.stopped()
        assertEquals(listOf("left"), events)
    }
}
