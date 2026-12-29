package com.ardia.research

import com.ardia.research.EarListening.Command
import com.ardia.research.EarListening.State
import com.ardia.research.ListeningOutput.Earpiece
import com.ardia.research.ListeningOutput.Speaker
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class EarListeningTest {
    @Test
    fun proximityScriptReadsTimesAndStates() {
        val script = ProximityScript.parse("6:far, 2:near ,9:1,bogus,10:sideways")
        assertEquals(listOf(ProximityScript.Step(2.0, true), ProximityScript.Step(6.0, false), ProximityScript.Step(9.0, true)), script?.steps)
        assertNull(ProximityScript.parse(""))
        assertNull(ProximityScript.parse("x:near"))
    }

    @Test
    fun holdingToTheEarBeforeTheAnswerStartsItWhenReady() {
        val listening = EarListening()
        assertEquals(Command.None, listening.proximity(isNear = true))
        assertEquals(Command.Start(Earpiece), listening.answerReady())
        assertEquals(State.Playing(Earpiece), listening.state)
    }

    @Test
    fun aReadyAnswerWaitsForTheEarOrTheSpeakerButton() {
        val listening = EarListening()
        assertEquals(Command.None, listening.answerReady())
        assertEquals(State.Waiting, listening.state)
        assertEquals(Command.None, listening.answerReady())
    }

    @Test
    fun loweringThePhonePausesAndRaisingItResumes() {
        val listening = EarListening()
        listening.answerReady()
        assertEquals(Command.Start(Earpiece), listening.proximity(isNear = true))
        assertEquals(Command.None, listening.proximity(isNear = true))
        assertEquals(Command.Pause, listening.proximity(isNear = false))
        assertEquals(State.Paused(Earpiece), listening.state)
        assertEquals(Command.Resume(Earpiece), listening.proximity(isNear = true))
        listening.finished()
        assertEquals(Command.None, listening.proximity(isNear = false))
        assertEquals(Command.Start(Earpiece), listening.proximity(isNear = true))
    }

    @Test
    fun speakerPlaybackSurvivesLoweringAndMovesToTheEar() {
        val listening = EarListening()
        assertEquals(Command.None, listening.toggleSpeaker())
        listening.answerReady()
        assertEquals(Command.Start(Speaker), listening.toggleSpeaker())
        assertEquals(Command.None, listening.proximity(isNear = false))
        assertEquals(Command.Reroute(Earpiece), listening.proximity(isNear = true))
        assertEquals(Command.Reroute(Speaker), listening.toggleSpeaker())
        assertEquals(Command.Pause, listening.toggleSpeaker())
        assertEquals(Command.Resume(Speaker), listening.toggleSpeaker())
    }

    @Test
    fun aFailedEarpieceRouteLeavesSpeechPaused() {
        val listening = EarListening()
        listening.answerReady()
        assertEquals(Command.Start(Earpiece), listening.proximity(isNear = true))
        listening.routeFailed()
        assertEquals(State.Paused(Earpiece), listening.state)
        assertEquals(Command.None, listening.proximity(isNear = false))
        assertEquals(Command.Resume(Earpiece), listening.proximity(isNear = true))
    }

    @Test
    fun aNewAnswerWaitsAgain() {
        val listening = EarListening()
        listening.answerReady()
        listening.toggleSpeaker()
        listening.reset()
        assertEquals(State.Waiting, listening.state)
        assertEquals(Command.None, listening.toggleSpeaker())
    }
}
