package com.ardia.browser

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PageMediaControlTest {
    private class Bench {
        var now = 10L
        var frame = frame()
        val posted = ArrayList<JSONObject>()
        val answers = ArrayList<Boolean>()
        var failPost: String? = null
        val control = PageMediaControl<String>({ now }, { now.toDouble() }, { _, data -> val body = JSONObject(data.removePrefix(PageMediaScript.PREFIX)); posted += body; body.optString("name") != failPost })

        fun start(play: Boolean = false) = control.start(frame, play, answers::add)

        fun report(state: PageMediaState, request: Int = 0, playback: Int = frame.report.playback, token: String = frame.report.token, ended: Boolean = false, systemPlay: Int = 0) {
            frame = frame(state, request, playback, token, ended, systemPlay)
            control.heard(frame.reply, PageMediaMessage.Report(frame.report))
        }

        fun answer(request: Int, accepted: Boolean = true, reply: String = frame.reply, playback: Int = posted.firstOrNull { it.optInt("request") == request && it.optString("name") != "cancelSystem" }?.optInt("stamp") ?: frame.report.playback, confirmed: Boolean = false) {
            control.heard(reply, PageMediaMessage.ControlAnswer(frame.report.token, request, playback, accepted, if (accepted) frame.report else null, confirmed))
        }

        fun pause() {
            assertTrue(start())
            report(PageMediaState.Paused, 1)
            answer(1)
            assertTrue(control.resumeUntil != null)
        }
    }

    @Test
    fun onlyTheIssuedPauseAndItsObservedTransitionCreateAnOffer() {
        val bench = Bench()
        bench.report(PageMediaState.Paused, 1)
        bench.answer(1)
        assertNull(bench.control.resumeUntil)
        bench.report(PageMediaState.Playing)
        assertTrue(bench.start())
        bench.answer(1)
        assertNull(bench.control.resumeUntil)
        assertEquals(listOf(false), bench.answers)
        val actual = Bench()
        actual.pause()
        assertEquals(listOf(true), actual.answers)
        assertEquals(10L + PageMediaControl.PAUSE_MILLIS, actual.control.resumeUntil)
    }

    @Test
    fun aPauseUndoneBeforeItsAnswerCannotOfferPlay() {
        val bench = Bench()
        bench.start()
        bench.report(PageMediaState.Paused, 1)
        bench.report(PageMediaState.Playing, playback = 2)
        bench.answer(1)
        assertEquals(listOf(false), bench.answers)
        assertNull(bench.control.resumeUntil)
    }

    @Test
    fun wrongFrameOrPlaybackAndLateAnswersCannotCompleteACommand() {
        val bench = Bench()
        bench.start()
        bench.report(PageMediaState.Paused, 1)
        bench.answer(1, reply = "other")
        bench.answer(1, playback = 2)
        assertTrue(bench.answers.isEmpty())
        bench.now += PageMediaControl.COMMAND_MILLIS
        bench.control.expire()
        bench.answer(1)
        assertEquals(listOf(false), bench.answers)
        assertEquals("cancelSystem", bench.posted.last().getString("name"))
    }

    @Test
    fun everyInvalidationWithdrawsTheOfferAndLaterMetadataCannotRestoreIt() {
        for (change in listOf<(Bench) -> Unit>(
            { it.control.heard("reply", PageMediaMessage.ControlGone("frame123", 1, 1)) },
            { it.control.forget("reply") },
            { it.control.clear() },
            { it.control.resetDocument() },
        )) {
            val bench = Bench()
            bench.pause()
            change(bench)
            bench.report(PageMediaState.Paused, 1)
            assertNull(bench.control.resumeUntil)
            assertFalse(bench.start(play = true))
        }
    }

    @Test
    fun aDuplicatePauseCannotReuseOrExtendTheOffer() {
        val bench = Bench()
        bench.pause()
        assertFalse(bench.start())
        assertNull(bench.control.resumeUntil)
    }

    @Test
    fun anAcknowledgedPlayWaitsForPlayingAndARefusalCannotBeRetried() {
        val bench = Bench()
        bench.pause()
        assertTrue(bench.start(play = true))
        assertNull(bench.control.resumeUntil)
        assertTrue(bench.control.playingPending)
        assertEquals("systemPlay", bench.posted.last().getString("name"))
        bench.answer(2, accepted = false)
        assertFalse(bench.control.playingPending)
        assertFalse(bench.start(play = true))
        val played = Bench()
        played.pause()
        played.start(play = true)
        played.report(PageMediaState.Playing, playback = 2, systemPlay = 2)
        played.answer(2)
        assertTrue(played.control.playingPending)
        played.answer(2, confirmed = true)
        assertEquals(listOf(true, true), played.answers)
        assertFalse(played.control.playingPending)
    }

    @Test
    fun deadlineCancelsOnlyItsOwnOperationAndDocumentTeardownReleasesTheWait() {
        val bench = Bench()
        bench.pause()
        bench.start(play = true)
        bench.now += PageMediaControl.COMMAND_MILLIS
        bench.control.expire()
        assertEquals(listOf(true, false), bench.answers)
        assertEquals(2, bench.posted.last().getInt("request"))
        bench.answer(2)
        assertEquals(listOf(true, false), bench.answers)
        val navigated = Bench()
        navigated.start()
        navigated.control.clear()
        assertEquals(listOf(false), navigated.answers)
    }

    @Test
    fun aFailedConfirmationPostCancelsTheWaitAndKeepsTheTentativeIdentitySuppressed() {
        val bench = Bench()
        bench.pause()
        bench.start(play = true)
        bench.report(PageMediaState.Playing, playback = 2, systemPlay = 2)
        bench.failPost = "confirmSystem"
        bench.answer(2)
        assertEquals(listOf(true, false), bench.answers)
        assertFalse(bench.control.playingPending)
        assertTrue(bench.control.soundSuppressed)
        assertTrue(bench.control.suppressed(bench.frame))
        bench.answer(2, confirmed = true)
        assertEquals(listOf(true, false), bench.answers)
    }

    @Test
    fun tentativePlaybackStaysSuppressedAfterTimeoutAndFreshIndependentPlaybackWorks() {
        val bench = Bench()
        bench.pause()
        bench.start(play = true)
        bench.report(PageMediaState.Playing, playback = 2, systemPlay = 2)
        assertTrue(bench.control.soundSuppressed)
        bench.now += PageMediaControl.COMMAND_MILLIS
        bench.control.expire()
        assertTrue(bench.control.suppressed(bench.frame))
        assertTrue(bench.control.soundSuppressed)
        bench.report(PageMediaState.Paused, playback = 9)
        assertTrue(bench.control.soundSuppressed)
        bench.report(PageMediaState.Playing, playback = 10)
        assertFalse(bench.control.soundSuppressed)
        assertFalse(bench.control.suppressed(bench.frame))
    }

    @Test
    fun aPausedDecoyCannotDisplaceTheExactAcknowledgedReceipt() {
        val bench = Bench()
        bench.pause()
        bench.report(PageMediaState.Paused, playback = 30, token = "decoy123")
        assertEquals("frame123", bench.control.view(bench.frame)!!.report.token)
        assertEquals(1, bench.control.view(bench.frame)!!.report.playback)
        assertTrue(bench.control.resumeUntil != null)
    }

    @Test
    fun restoringTheSameReplyAndTokenCannotAcceptTheRetiredDocumentsAnswer() {
        val bench = Bench()
        bench.start()
        bench.control.resetDocument()
        bench.answers.clear()
        bench.start()
        bench.report(PageMediaState.Paused, 2)
        bench.answer(1)
        assertTrue(bench.answers.isEmpty())
        assertNull(bench.control.resumeUntil)
        bench.answer(2)
        assertEquals(listOf(true), bench.answers)
    }

    @Test
    fun aConfirmedPlaybackThatPausesDoesNotKeepItsPlayingReceiptForTheConfirmationHold() {
        val bench = Bench()
        bench.pause()
        bench.start(play = true)
        bench.report(PageMediaState.Playing, playback = 2, systemPlay = 2)
        bench.answer(2)
        bench.answer(2, confirmed = true)
        bench.report(PageMediaState.Paused, playback = 2)
        assertNull(bench.control.holdUntil)
        assertEquals(PageMediaState.Paused, bench.control.view(bench.frame)!!.report.state)
    }

    @Test
    fun aConfirmedFramesSourceDisappearanceRevokesWarmWithoutClearingOtherPlayingFrames() {
        val bench = Bench()
        bench.pause()
        bench.start(play = true)
        bench.report(PageMediaState.Playing, playback = 2, systemPlay = 2)
        bench.answer(2)
        bench.answer(2, confirmed = true)
        val unrelated = frame(PageMediaState.Playing, playback = 10, token = "other123")
        bench.control.heard("other", PageMediaMessage.Report(PageMediaReport("frame123", PageMediaState.None)))
        assertEquals(2, bench.control.view(unrelated)!!.report.playback)
        bench.control.heard("reply", PageMediaMessage.Report(PageMediaReport("frame123", PageMediaState.None)))
        assertNull(bench.control.holdUntil)
        assertEquals(10, bench.control.view(unrelated)!!.report.playback)
    }

    @Test
    fun theConfirmedReceiptPublishesItsNewIdentityBeforeAnyOrdinaryPlayingReportArrives() {
        val bench = Bench()
        bench.pause()
        bench.start(play = true)
        bench.frame = frame(PageMediaState.Playing, playback = 2, systemPlay = 2)
        bench.answer(2)
        bench.answer(2, confirmed = true)
        bench.report(PageMediaState.Playing, playback = 2)
        assertFalse(bench.control.suppressed(bench.frame))
        assertFalse(bench.control.soundSuppressed)
        assertEquals(PageMediaState.Playing, bench.control.view(bench.frame)!!.report.state)
        bench.now += PageMediaControl.COMMAND_MILLIS
        bench.control.expire()
        assertFalse(bench.control.suppressed(bench.frame))
    }

    @Test
    fun sleepCountsAgainstTheFixedPauseAndCommandDeadlines() {
        var awake = 10L
        var elapsed = 100L
        val frames = PageMediaFrames<String>()
        frames.heard(PageMediaMessage.Report(PageMediaReport("frame123", PageMediaState.Playing, playback = 1)), "reply", awake, 0.0)
        val results = ArrayList<Boolean>()
        val control = PageMediaControl<String>({ awake }, { 10.0 }, { _, _ -> true }, { elapsed })
        control.start(frames.best(), false, results::add)
        elapsed += PageMediaControl.COMMAND_MILLIS
        control.expire()
        assertEquals(listOf(false), results)
        awake += 1
        assertNull(control.dueAt)
    }

    @Test
    fun theTenMinuteDeadlineDoesNotMoveWhenMetadataReportsArrive() {
        val bench = Bench()
        bench.pause()
        bench.now += PageMediaControl.PAUSE_MILLIS - 1
        bench.report(PageMediaState.Paused, 1)
        assertEquals(10L + PageMediaControl.PAUSE_MILLIS, bench.control.resumeUntil)
        bench.now++
        bench.control.expire()
        bench.report(PageMediaState.Paused, 1)
        assertNull(bench.control.resumeUntil)
    }

    companion object {
        private fun frame(state: PageMediaState = PageMediaState.Playing, request: Int = 0, playback: Int = 1, token: String = "frame123", ended: Boolean = false, systemPlay: Int = 0) =
            PageMediaFrames.Frame(PageMediaReport(token, state, playback = playback, systemPause = request, systemPlay = systemPlay, ended = ended), "reply", 0, 0.0, 0, 0.0, if (state == PageMediaState.Paused) 0 else null)
    }
}
