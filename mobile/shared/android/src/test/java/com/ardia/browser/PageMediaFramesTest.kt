package com.ardia.browser

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PageMediaFramesTest {
    private fun heard(frames: PageMediaFrames<String>, reply: String, body: String, now: Long) {
        frames.heard(PageMediaMessage.parse(PageMediaScript.PREFIX + body)!!, reply, now, now.toDouble())
    }

    private fun order(frames: PageMediaFrames<String>, command: String, seconds: Double? = null): Pair<String, JSONObject>? =
        frames.order(command, seconds)?.let { it.reply to JSONObject(it.message.removePrefix(PageMediaScript.PREFIX)) }

    @Test
    fun fullscreenVideoKeepsCommandsAndStateWhenAnotherFrameStartsAudio() {
        val frames = PageMediaFrames<String>()
        heard(frames, "video", """{"type":"media","token":"aaaaaaaa","state":"paused","hasVideo":true,"isFullscreen":true,"duration":3,"playback":1}""", 1)
        heard(frames, "audio", """{"type":"media","token":"bbbbbbbb","state":"playing","duration":120,"playback":2}""", 2)
        assertEquals("video", frames.best()!!.reply)
        assertEquals("video", order(frames, "seek", 1.0)!!.first)
        heard(frames, "video", """{"type":"media","token":"aaaaaaaa","state":"paused","hasVideo":true,"isFullscreen":false,"duration":3,"playback":1}""", 3)
        assertEquals("audio", frames.best()!!.reply)
    }

    @Test
    fun commandsGoToTheFrameWhoseMediaThePageShows() {
        val frames = PageMediaFrames<String>()
        heard(frames, "top", """{"type":"hello","token":"aaaaaaaa"}""", 1)
        heard(frames, "top", """{"type":"media","token":"aaaaaaaa","state":"paused","duration":60,"plays":1}""", 2)
        heard(frames, "player", """{"type":"media","token":"bbbbbbbb","state":"playing","duration":900,"plays":1,"canNext":true}""", 3)
        val play = order(frames, "pause")!!
        assertEquals("player", play.first)
        assertEquals("bbbbbbbb", play.second.getString("token"))
        assertEquals("pause", play.second.getString("name"))
        assertEquals("player", order(frames, "next")!!.first)
        assertNull(order(frames, "previous"))
        heard(frames, "player", """{"type":"media","token":"bbbbbbbb","state":"none","plays":1}""", 4)
        assertEquals("top", order(frames, "play")!!.first)
        heard(frames, "top", """{"type":"media","token":"aaaaaaaa","state":"none"}""", 5)
        assertNull(order(frames, "play"))
    }

    @Test
    fun onlyOfferedSkipsAndKnownCommandsAreSent() {
        val frames = PageMediaFrames<String>()
        heard(frames, "top", """{"type":"media","token":"aaaaaaaa","state":"playing","duration":60,"plays":1}""", 1)
        assertEquals(-15, order(frames, "skip", -15.0)!!.second.getInt("seconds"))
        assertEquals(30, order(frames, "skip", 30.0)!!.second.getInt("seconds"))
        for (seconds in listOf(null, 0.0, 14.9, 45.0, Double.NaN, Double.POSITIVE_INFINITY)) assertNull("$seconds", order(frames, "skip", seconds))
        for (command in listOf("pictureInPicture", "leavePictureInPicture", "depart", "leave", "keepPlaying", "returned", "sync", "")) assertNull(command, order(frames, command))
        assertEquals(setOf("token", "name"), order(frames, "play")!!.second.keys().asSequence().toSet())
    }

    @Test
    fun aSeekSendsAWholeSecondAndRefusesANegativeOrUnreadableOne() {
        val frames = PageMediaFrames<String>()
        heard(frames, "top", """{"type":"media","token":"aaaaaaaa","state":"playing","duration":60,"plays":1}""", 1)
        assertEquals(42, order(frames, "seek", 41.6)!!.second.getInt("seconds"))
        assertEquals(0, order(frames, "seek", 0.0)!!.second.getInt("seconds"))
        for (seconds in listOf(null, -1.0, Double.NaN, Double.POSITIVE_INFINITY, 8.0 * 24 * 3600)) assertNull("$seconds", order(frames, "seek", seconds))
    }

    @Test
    fun aRateSendsHundredthsBetweenAQuarterAndFourTimes() {
        val frames = PageMediaFrames<String>()
        heard(frames, "top", """{"type":"media","token":"aaaaaaaa","state":"playing","duration":60,"plays":1}""", 1)
        assertEquals(125, order(frames, "rate", 1.25)!!.second.getInt("seconds"))
        for (rate in listOf(null, 0.1, 4.5, Double.NaN)) assertNull("$rate", order(frames, "rate", rate))
    }

    @Test
    fun theNewestPlayingSessionWinsAndAPausedOneKeepsWhenItPaused() {
        val frames = PageMediaFrames<String>()
        heard(frames, "a", """{"type":"media","token":"aaaaaaaa","state":"playing","plays":1}""", 10)
        heard(frames, "b", """{"type":"media","token":"bbbbbbbb","state":"playing","plays":1}""", 20)
        heard(frames, "a", """{"type":"media","token":"aaaaaaaa","state":"playing","plays":1,"position":5}""", 30)
        assertEquals("bbbbbbbb", frames.best()!!.report.token)
        heard(frames, "b", """{"type":"media","token":"bbbbbbbb","state":"paused","plays":1}""", 40)
        heard(frames, "b", """{"type":"media","token":"bbbbbbbb","state":"paused","plays":1,"position":3}""", 50)
        assertEquals("aaaaaaaa", frames.best()!!.report.token)
        frames.heard(PageMediaMessage.parse(PageMediaScript.PREFIX + """{"type":"media","token":"aaaaaaaa","state":"none"}""")!!, "a", 60, 60.0)
        assertEquals(40L, frames.best()!!.pausedAt)
        assertEquals(20L, frames.best()!!.startedAt)
    }

    @Test
    fun aFrameCanOnlySpeakForItself() {
        val frames = PageMediaFrames<String>()
        heard(frames, "player", """{"type":"media","token":"aaaaaaaa","state":"playing","plays":1,"duration":900}""", 1)
        heard(frames, "ad", """{"type":"media","token":"aaaaaaaa","state":"none"}""", 2)
        heard(frames, "ad", """{"type":"media","token":"aaaaaaaa","state":"paused","plays":1,"duration":900}""", 3)
        heard(frames, "ad", """{"type":"gone","token":"aaaaaaaa"}""", 4)
        val best = frames.best()!!
        assertEquals("player", best.reply)
        assertEquals(PageMediaState.Playing, best.report.state)
        assertEquals(1, frames.reporting)
    }

    @Test
    fun aSenderHoldsOneRecordHoweverManyTokensItSends() {
        val frames = PageMediaFrames<String>()
        heard(frames, "player", """{"type":"media","token":"pppppppp","state":"paused","plays":1,"duration":900}""", 1)
        for (index in 0 until 20) heard(frames, "ad", """{"type":"media","token":"ad${index.toString().padStart(6, '0')}","state":"paused","plays":1,"duration":60}""", 10L + index)
        assertEquals(2, frames.reporting)
        for (index in 0 until 20) heard(frames, "frame$index", """{"type":"media","token":"fr${index.toString().padStart(6, '0')}","state":"paused","plays":1,"duration":60}""", 100L + index)
        assertTrue(frames.reporting <= PageMediaFrames.REPORTING_FRAMES)
    }

    @Test
    fun aPauseAndResumeWhileTheWebViewMovesKeepTheSession() {
        val frames = PageMediaFrames<String>()
        heard(frames, "top", """{"type":"media","token":"aaaaaaaa","state":"playing","plays":1,"duration":900}""", 10)
        frames.transferring(700)
        heard(frames, "top", """{"type":"media","token":"aaaaaaaa","state":"paused","plays":1,"duration":900}""", 105)
        assertEquals(PageMediaState.Playing, frames.best()!!.report.state)
        heard(frames, "top", """{"type":"media","token":"aaaaaaaa","state":"playing","plays":2,"duration":900}""", 116)
        assertEquals(10L, frames.best()!!.startedAt)
        assertEquals(10.0, frames.best()!!.startedWallMs, 0.0)
        assertFalse(frames.settle(700))
        assertNull(frames.nextSettle)
    }

    @Test
    fun aPauseThatOutlastsTheMoveEndsTheSessionAndALaterPlayStartsANewOne() {
        val frames = PageMediaFrames<String>()
        heard(frames, "top", """{"type":"media","token":"aaaaaaaa","state":"playing","plays":1,"duration":900}""", 10)
        frames.transferring(700)
        heard(frames, "top", """{"type":"media","token":"aaaaaaaa","state":"paused","plays":1,"duration":900}""", 105)
        assertEquals(700L, frames.nextSettle)
        assertFalse(frames.settle(699))
        assertTrue(frames.settle(700))
        assertEquals(PageMediaState.Paused, frames.best()!!.report.state)
        assertEquals(105L, frames.best()!!.pausedAt)
        heard(frames, "top", """{"type":"media","token":"aaaaaaaa","state":"playing","plays":2,"duration":900}""", 900)
        assertEquals(900L, frames.best()!!.startedAt)
        heard(frames, "top", """{"type":"media","token":"aaaaaaaa","state":"paused","plays":2,"duration":900}""", 950)
        heard(frames, "top", """{"type":"media","token":"aaaaaaaa","state":"playing","plays":3,"duration":900}""", 960)
        assertEquals(960L, frames.best()!!.startedAt)
    }

    @Test
    fun aRefreshAsksTheShownFrameForItsStateAgain() {
        val frames = PageMediaFrames<String>()
        assertNull(frames.refreshOrder())
        heard(frames, "player", """{"type":"media","token":"aaaaaaaa","state":"playing","plays":1}""", 1)
        val refresh = frames.refreshOrder()!!
        assertEquals("player", refresh.reply)
        assertEquals("report", JSONObject(refresh.message.removePrefix(PageMediaScript.PREFIX)).getString("name"))
    }
}
