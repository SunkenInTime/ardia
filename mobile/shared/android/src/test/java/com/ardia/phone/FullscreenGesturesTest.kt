package com.ardia.phone

import android.app.Activity
import android.media.AudioManager
import android.view.MotionEvent
import android.view.View
import android.widget.FrameLayout
import com.ardia.browser.FullscreenPlayback
import com.ardia.browser.FullscreenVideo
import com.ardia.browser.VideoClock
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class FullscreenGesturesTest {
    @Test
    fun doubleTapSeekRequiresBothTouchesToStartOutsideEdgesAndControls() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        for ((first, second) in listOf(800f to 800f, 5f to 5f, 50f to 5f, 5f to 50f, 780f to 780f, 800f to 780f, 780f to 800f)) {
            val frame = FrameLayout(activity).apply { layout(0, 0, 1000, 1000) }
            val skips = mutableListOf<Double>()
            val playback = object : FullscreenPlayback {
                override fun clock() = VideoClock(10.0, 100.0, true)
                override fun seek(seconds: Double) = true
                override fun skip(seconds: Double): Boolean { skips.add(seconds); return false }
            }
            val gestures = FullscreenGestures(activity, frame, playback)
            gestures.blocked = { x, _ -> x == 780f }
            for ((index, x) in listOf(first, second).withIndex()) {
                val down = 100L + index * 100L
                for ((action, at) in listOf(MotionEvent.ACTION_DOWN to down, MotionEvent.ACTION_UP to down + 30)) {
                    val event = MotionEvent.obtain(down, at, action, x, 500f, 0)
                    gestures.observe(event)
                    event.recycle()
                }
            }
            assertEquals("$first then $second", if (first == 800f && second == 800f) 1 else 0, skips.size)
            gestures.release()
        }
    }

    @Test
    fun aSecondPointerCancelsSeekingAndLevelDragsUntilTheNextDown() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        for ((x, endX, endY) in listOf(Triple(500f, 700f, 500f), Triple(200f, 200f, 300f), Triple(800f, 800f, 300f))) {
            val frame = FrameLayout(activity).apply { layout(0, 0, 1000, 1000) }
            val seeks = mutableListOf<Double>()
            val playback = object : FullscreenPlayback {
                override fun clock() = VideoClock(10.0, 100.0, true)
                override fun seek(seconds: Double): Boolean { seeks.add(seconds); return true }
                override fun skip(seconds: Double) = true
            }
            val gestures = FullscreenGestures(activity, frame, playback)
            fun send(action: Int, x: Float, y: Float) {
                val event = MotionEvent.obtain(100, 200, action, x, y, 0)
                gestures.handle(event)
                event.recycle()
            }
            send(MotionEvent.ACTION_DOWN, x, 500f)
            send(MotionEvent.ACTION_MOVE, endX, endY)
            send(MotionEvent.ACTION_POINTER_DOWN, endX, endY)
            val brightness = activity.window.attributes.screenBrightness
            val audio = activity.getSystemService(AudioManager::class.java)
            val volume = audio.getStreamVolume(AudioManager.STREAM_MUSIC)
            send(MotionEvent.ACTION_MOVE, 50f, 50f)
            send(MotionEvent.ACTION_UP, 50f, 50f)
            assertTrue(seeks.isEmpty())
            assertEquals(brightness, activity.window.attributes.screenBrightness, 0f)
            assertEquals(volume, audio.getStreamVolume(AudioManager.STREAM_MUSIC))
            send(MotionEvent.ACTION_DOWN, 500f, 500f)
            send(MotionEvent.ACTION_MOVE, 700f, 500f)
            send(MotionEvent.ACTION_UP, 700f, 500f)
            assertEquals(30.0, seeks.single(), 0.001)
            gestures.release()
        }
    }

    @Test
    fun theLeftAndRightFifthsAreSidesAndTheMiddleIsNeither() {
        assertEquals(VideoGestureMath.Side.Start, VideoGestureMath.side(100f, 1000))
        assertEquals(VideoGestureMath.Side.Middle, VideoGestureMath.side(500f, 1000))
        assertEquals(VideoGestureMath.Side.End, VideoGestureMath.side(900f, 1000))
    }

    @Test
    fun aSwipeUpRaisesTheLevelAndItStaysBetweenEmptyAndFull() {
        assertEquals(0.75f, VideoGestureMath.level(0.5f, 200f, 1000), 0.001f)
        assertEquals(1f, VideoGestureMath.level(0.9f, 5000f, 1000), 0.001f)
        assertEquals(0f, VideoGestureMath.level(0.1f, -5000f, 1000), 0.001f)
    }

    @Test
    fun aFullWidthDragSeeksAtMostThreeMinutesAndStaysInsideTheVideo() {
        assertEquals(180.0, VideoGestureMath.seekSpan(3600.0), 0.0)
        assertEquals(30.0, VideoGestureMath.seekSpan(10.0), 0.0)
        assertEquals(190.0, VideoGestureMath.seekTarget(100.0, 3600.0, 500f, 1000), 0.001)
        assertEquals(0.0, VideoGestureMath.seekTarget(5.0, 3600.0, -1000f, 1000), 0.0)
        assertEquals(10.0, VideoGestureMath.seekTarget(9.0, 10.0, 1000f, 1000), 0.0)
    }

    @Test
    fun timesReadAsMinutesOrHours() {
        assertEquals("0:07", VideoGestureMath.time(7.2))
        assertEquals("4:05", VideoGestureMath.time(245.0))
        assertEquals("1:01:01", VideoGestureMath.time(3661.0))
        assertEquals("−0:15", VideoGestureMath.change(-15.0))
    }

    @Test
    fun speedsCycleLikeSamsungsAndLabelsKeepOneDecimal() {
        assertEquals(1.25, PlayerMath.nextSpeed(1.0), 0.0)
        assertEquals(0.5, PlayerMath.nextSpeed(2.0), 0.0)
        assertEquals(1.0, PlayerMath.nextSpeed(0.75), 0.0)
        assertEquals(1.0, PlayerMath.nextSpeed(3.0), 0.0)
        assertEquals("1.0x", PlayerMath.speedLabel(1.0))
        assertEquals("1.25x", PlayerMath.speedLabel(1.25))
        assertEquals("0.5x", PlayerMath.speedLabel(0.5))
    }

    @Test
    fun fillScalesAWideVideoUpToCoverATallScreen() {
        assertEquals(1f, PlayerMath.fillScale(1920, 1080, 16.0 / 9), 0.001f)
        assertEquals((2424.0 / 1080 / (16.0 / 9)).toFloat(), PlayerMath.fillScale(2424, 1080, 16.0 / 9), 0.001f)
        assertEquals(1f, PlayerMath.fillScale(1080, 2424, 0.0), 0f)
    }

    @Test
    fun controlsHideAfterThreeSecondsOnlyWhilePlayingAndNotScrubbing() {
        assertTrue(PlayerMath.hidesChrome(shown = true, playing = true, scrubbing = false, now = 4000, shownAt = 500))
        assertTrue(!PlayerMath.hidesChrome(shown = true, playing = false, scrubbing = false, now = 4000, shownAt = 500))
        assertTrue(!PlayerMath.hidesChrome(shown = true, playing = true, scrubbing = true, now = 4000, shownAt = 500))
        assertTrue(!PlayerMath.hidesChrome(shown = true, playing = true, scrubbing = false, now = 3000, shownAt = 500))
    }

    @Test
    fun leavingFullscreenGivesTheWindowItsBrightnessBack() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        val before = activity.window.attributes.screenBrightness
        val host = FullscreenHost()
        val playback = object : FullscreenPlayback {
            override fun clock() = VideoClock(10.0, 100.0, true)
            override fun seek(seconds: Double) = true
            override fun skip(seconds: Double) = true
        }
        host.show(activity, FullscreenVideo(View(activity), playback) {})
        val dimmed = activity.window.attributes.apply { screenBrightness = 0.2f }
        activity.window.attributes = dimmed
        host.hide("exited")
        assertEquals(before, activity.window.attributes.screenBrightness, 0f)
        assertTrue(!host.isShowing)
    }
}
