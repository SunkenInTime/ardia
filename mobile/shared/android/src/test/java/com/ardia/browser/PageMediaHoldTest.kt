package com.ardia.browser

import android.view.View
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PageMediaHoldTest {
    private fun video(startedAt: Long) = PageMediaKeeper.Claim(playing = true, hasVideo = true, startedAt = startedAt, pausedAt = null)

    private fun pausedVideo(at: Long) = PageMediaKeeper.Claim(playing = false, hasVideo = true, startedAt = 0, pausedAt = at)

    @Test
    fun withoutAHoldEveryWindowChangeReachesTheWebViewAsBefore() {
        val passed = ArrayList<Int>()
        val window = PageMediaWindow { passed += it }
        window.changed(View.VISIBLE)
        window.changed(View.GONE)
        window.changed(View.VISIBLE)
        assertEquals(listOf(View.VISIBLE, View.GONE, View.VISIBLE), passed)
    }

    @Test
    fun aHeldWindowStaysVisibleWhileAwayAndTheRealStateArrivesWhenTheHoldEnds() {
        val passed = ArrayList<Int>()
        val window = PageMediaWindow { passed += it }
        window.changed(View.VISIBLE)
        window.hold(true)
        window.changed(View.GONE)
        window.changed(View.INVISIBLE)
        assertEquals(listOf(View.VISIBLE), passed)
        window.hold(false)
        assertEquals(listOf(View.VISIBLE, View.INVISIBLE), passed)
        window.hold(true)
        assertEquals(listOf(View.VISIBLE, View.INVISIBLE, View.VISIBLE), passed)
        window.changed(View.VISIBLE)
        window.hold(false)
        assertEquals(listOf(View.VISIBLE, View.INVISIBLE, View.VISIBLE), passed)
    }

    @Test
    fun onlyTheNewestPlayingVideoIsHeldAndNothingWithKeepPlayingOff() {
        val keeper = PageMediaKeeper()
        keeper.claim("older", video(startedAt = 10), now = 10)
        keeper.claim("newer", video(startedAt = 20), now = 20)
        keeper.claim("music", PageMediaKeeper.Claim(playing = true, hasVideo = false, startedAt = 30, pausedAt = null), now = 30)
        assertEquals("newer", keeper.visibleHold(40, keepsPlaying = true))
        assertNull(keeper.visibleHold(40, keepsPlaying = false))
    }

    @Test
    fun aPausedVideoStaysHeldThroughTheSoundGraceAndTheCheckIsScheduledThen() {
        val keeper = PageMediaKeeper()
        keeper.claim("video", pausedVideo(at = 100), now = 100)
        assertEquals("video", keeper.visibleHold(100 + SoundHold.GRACE_MILLIS - 1, keepsPlaying = true))
        assertEquals(100 + SoundHold.GRACE_MILLIS, keeper.nextCheckAt(200))
        assertNull(keeper.visibleHold(100 + SoundHold.GRACE_MILLIS, keepsPlaying = true))
    }

    private fun report(state: String, position: Double, ended: Any? = null) =
        PageMediaScript.PREFIX + org.json.JSONObject().put("type", "media").put("token", "vvvvvvvv").put("state", state).put("plays", 1).put("duration", 90).put("position", position).put("hasVideo", true).apply { if (ended != null) put("ended", ended) }

    @Test
    fun aVideoThatEndsIsReleasedOneSecondAfterItsEndedReportWhileAPausedOneIsHeldThroughTheGrace() {
        val keeper = PageMediaKeeper()
        val intake = PageMediaIntake<String>()
        keeper.take("video", intake.offer("frame", report("playing", 10.0), 0, 0.0)!!, 0)
        keeper.take("video", intake.offer("frame", report("paused", 90.0, ended = true), 500, 500.0)!!, 500)
        assertEquals("video", keeper.visibleHold(500 + PageMediaKeeper.LINGER_MS - 1, keepsPlaying = true))
        assertEquals(500 + PageMediaKeeper.LINGER_MS, keeper.nextCheckAt(600))
        assertNull(keeper.visibleHold(500 + PageMediaKeeper.LINGER_MS, keepsPlaying = true))
        keeper.take("video", intake.offer("frame", report("playing", 0.0), 5_000, 5_000.0)!!, 5_000)
        keeper.take("video", intake.offer("frame", report("paused", 40.0, ended = false), 6_000, 6_000.0)!!, 6_000)
        assertEquals("video", keeper.visibleHold(6_000 + PageMediaKeeper.LINGER_MS, keepsPlaying = true))
        assertEquals("video", keeper.visibleHold(6_000 + SoundHold.GRACE_MILLIS - 1, keepsPlaying = true))
    }

    @Test
    fun aPauseAtTheVeryEndOrAfterSeekingThereIsHeldThroughTheGraceBecauseOnlyTheElementSaysEnded() {
        for ((position, ended) in listOf(89.8 to null, 90.0 to false, 90.0 to "true", 90.0 to 1)) {
            val keeper = PageMediaKeeper()
            val intake = PageMediaIntake<String>()
            keeper.take("video", intake.offer("frame", report("playing", 80.0), 0, 0.0)!!, 0)
            keeper.take("video", intake.offer("frame", report("paused", position, ended), 500, 500.0)!!, 500)
            assertEquals("$position $ended", "video", keeper.visibleHold(500 + SoundHold.GRACE_MILLIS - 1, keepsPlaying = true))
        }
        val keeper = PageMediaKeeper()
        val intake = PageMediaIntake<String>()
        keeper.take("video", intake.offer("frame", report("playing", 90.0, ended = true), 0, 0.0)!!, 0)
        assertEquals("video", keeper.visibleHold(PageMediaKeeper.LINGER_MS + 1, keepsPlaying = true))
    }

    @Test
    fun theCheckFallsWhenTheHeldPausedVideoIsReleasedEvenAfterNewerPausesHaveLapsed() {
        val keeper = PageMediaKeeper()
        keeper.claim("a", pausedVideo(at = 100), now = 100)
        keeper.claim("b", pausedVideo(at = 20_000).copy(ended = true), now = 20_000)
        keeper.claim("c", pausedVideo(at = 20_100).copy(ended = true), now = 20_100)
        val now = 21_200L
        assertEquals("a", keeper.visibleHold(now, keepsPlaying = true))
        assertEquals(100 + SoundHold.GRACE_MILLIS, keeper.nextCheckAt(now))
        assertNull(keeper.visibleHold(100 + SoundHold.GRACE_MILLIS, keepsPlaying = true))
        assertEquals("c", keeper.visibleHold(20_500, keepsPlaying = true))
        assertEquals(20_100 + PageMediaKeeper.LINGER_MS, keeper.nextCheckAt(20_500))
    }

    @Test
    fun aVideoThatGoesAwayIsReleasedOneSecondLater() {
        val keeper = PageMediaKeeper()
        keeper.claim("video", video(startedAt = 0), now = 0)
        keeper.claim("video", null, now = 500)
        assertEquals("video", keeper.visibleHold(500 + PageMediaKeeper.LINGER_MS - 1, keepsPlaying = true))
        assertNull(keeper.visibleHold(500 + PageMediaKeeper.LINGER_MS, keepsPlaying = true))
        keeper.claim("video", video(startedAt = 2_000), now = 2_000)
        keeper.forget("video")
        assertNull(keeper.visibleHold(2_000, keepsPlaying = true))
    }

    @Test
    fun theSessionsMediaIdNeverNamesThePageAndChangesOnlyWithIt() {
        fun item(pageId: String) = PageMediaSessionItem(pageId, pageId == "secret-tab", true, true, "", "", null, null, 0, 1f, 0.0, 1.0, false, false)
        PageMediaSessionHub.publish(item("tab-123"), 15)
        val first = PageMediaSessionHub.mediaId
        PageMediaSessionHub.publish(item("tab-123").copy(positionMs = 9), 15)
        assertEquals(first, PageMediaSessionHub.mediaId)
        PageMediaSessionHub.publish(item("secret-tab"), 15)
        val second = PageMediaSessionHub.mediaId
        assertTrue(first != second)
        for (id in listOf(first, second)) assertTrue(id, !id.contains("tab"))
        PageMediaSessionHub.publish(null, 15)
    }

    @Test
    fun theHeldViewIsNotPausedOnLeavingAndIsPausedWhenItsHoldEndsWhileAway() {
        val held = mutableSetOf("video")
        val events = mutableListOf<String>()
        val lifecycle = WebViewLifecyclePause(
            live = { listOf("video", "text") },
            pauseView = { events += "pause:$it" },
            resumeView = { events += "resume:$it" },
            pauseTimers = { events += "pauseTimers" },
            resumeTimers = { events += "resumeTimers" },
            keepsRunning = { it in held },
        )
        lifecycle.leaveFront()
        assertEquals(listOf("pause:text"), events)
        events.clear()
        held.clear()
        lifecycle.keepsRunningChanged()
        assertEquals(listOf("pause:video", "pauseTimers"), events)
        events.clear()
        held += "video"
        lifecycle.keepsRunningChanged()
        assertEquals(listOf("resume:video", "resumeTimers"), events)
        events.clear()
        lifecycle.enterFront()
        assertEquals(listOf("resume:video", "resume:text"), events)
        events.clear()
        lifecycle.keepsRunningChanged()
        assertEquals(emptyList<String>(), events)
    }
}
