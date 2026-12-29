package com.ardia.android.ui

import android.app.Application
import android.os.Looper
import android.view.MotionEvent
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusDirection
import androidx.compose.ui.focus.FocusManager
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.hapticfeedback.HapticFeedback
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.unit.dp
import java.io.File
import java.time.Duration
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = Application::class)
class PulledDeckTest {
    @get:Rule
    val frames = ComposeFrames()

    private val still = object : HapticFeedback {
        override fun performHapticFeedback(hapticFeedbackType: HapticFeedbackType) = Unit
    }
    private val transition = DeckTransitionController().apply { placeOfPulledPage = { pulledPlace } }
    private var opened = 0
    private var pictures = 0
    private val pull = DeckPull(transition, density = 1f, still, preparePicture = { pictures += 1 }, openDeck = { opened += 1 })
    private lateinit var activity: ComponentActivity
    private var height = 0f
    private val reached = mutableSetOf<String>()

    private fun idle() = shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(50))

    private fun showTheLayerOverTheTabs() {
        activity = Robolectric.buildActivity(ComponentActivity::class.java).setup().get()
        activity.setContent {
            val bar = with(LocalDensity.current) { 60f.toDp() }
            Box(Modifier.fillMaxSize().catchesReturningPage(transition, pull, bar))
        }
        idle()
        height = activity.window.decorView.height.toFloat()
    }

    private fun swipeUpFrom(y: Float, ends: Int) {
        var at = 0L
        fun touch(action: Int, y: Float) {
            val event = MotionEvent.obtain(0L, at, action, 100f, y, 0)
            activity.window.decorView.dispatchTouchEvent(event)
            event.recycle()
            at += 16L
        }
        touch(MotionEvent.ACTION_DOWN, y)
        for (step in 1..5) touch(MotionEvent.ACTION_MOVE, y - step * 20f)
        touch(ends, y - 100f)
        idle()
    }

    private fun returning() {
        transition.beginPull()
        transition.endPull()
        assertTrue(transition.isReturning)
    }

    @Test
    fun aSecondSwipeFromTheBarCatchesThePageThatGoesBack() {
        showTheLayerOverTheTabs()
        returning()
        swipeUpFrom(height - 20f, MotionEvent.ACTION_UP)
        assertEquals(1, opened)
        assertEquals(DeckTransitionPhase.PullingDeck, transition.active?.phase)
        assertEquals("the page still has its picture", 0, pictures)
    }

    @Test
    fun aCaughtPageGoesBackWhenTheSystemTakesTheTouch() {
        showTheLayerOverTheTabs()
        returning()
        swipeUpFrom(height - 20f, MotionEvent.ACTION_CANCEL)
        assertEquals(0, opened)
        assertTrue(transition.isReturning)
    }

    @Test
    fun aSwipeOverTheTabsCatchesNothing() {
        showTheLayerOverTheTabs()
        returning()
        swipeUpFrom(height / 2f, MotionEvent.ACTION_UP)
        assertEquals(0, opened)
        assertTrue(transition.isReturning)
    }

    private fun fingers(action: Int, at: Long, vararg ys: Float) {
        val ids = Array(ys.size) { MotionEvent.PointerProperties().apply { id = it; toolType = MotionEvent.TOOL_TYPE_FINGER } }
        val spots = Array(ys.size) { MotionEvent.PointerCoords().apply { x = 100f + it * 80f; y = ys[it] } }
        val event = MotionEvent.obtain(0L, at, action, ys.size, ids, spots, 0, 0, 1f, 1f, 0, 0, 0, 0)
        activity.window.decorView.dispatchTouchEvent(event)
        event.recycle()
    }

    @Test
    fun theFirstFingerKeepsThePageWhileASecondOneMoves() {
        showTheLayerOverTheTabs()
        returning()
        val bar = height - 20f
        val second = 1 shl MotionEvent.ACTION_POINTER_INDEX_SHIFT
        fingers(MotionEvent.ACTION_DOWN, 0L, bar)
        fingers(MotionEvent.ACTION_MOVE, 16L, bar - 20f)
        val held = transition.pullProgress
        assertTrue(held > 0f)
        fingers(MotionEvent.ACTION_POINTER_DOWN or second, 32L, bar - 20f, bar)
        fingers(MotionEvent.ACTION_MOVE, 48L, bar - 20f, bar - 200f)
        fingers(MotionEvent.ACTION_POINTER_UP or second, 64L, bar - 20f, bar - 200f)
        assertEquals(held, transition.pullProgress, 0f)
        assertEquals(DeckTransitionPhase.PullingDeck, transition.active?.phase)
        assertEquals(0, opened)
        fingers(MotionEvent.ACTION_MOVE, 80L, bar - 80f)
        fingers(MotionEvent.ACTION_UP, 96L, bar - 80f)
        assertEquals(1, opened)
    }

    @Test
    fun aSecondFingerNeverTakesThePageFromTheFirst() {
        showTheLayerOverTheTabs()
        transition.beginPull()
        val held = transition.active
        swipeUpFrom(height - 20f, MotionEvent.ACTION_UP)
        assertEquals(0, opened)
        assertEquals(held, transition.active)
    }

    @Composable
    private fun Focusable(name: String) = Box(Modifier.size(20.dp).onFocusChanged { if (it.isFocused) reached += name }.focusable())

    @Test
    fun aKeyboardReachesTheTabsOnlyOnceTheyAreOpen() {
        lateinit var keyboard: FocusManager
        activity = Robolectric.buildActivity(ComponentActivity::class.java).setup().get()
        activity.setContent {
            keyboard = LocalFocusManager.current
            Column {
                Focusable("page")
                Box(Modifier.outOfReachWhilePulled(transition)) { Focusable("Close Tab") }
            }
        }
        transition.beginPull()
        idle()
        val goThroughAll = {
            repeat(4) {
                keyboard.moveFocus(FocusDirection.Next)
                idle()
            }
        }
        goThroughAll()
        assertEquals(setOf("page"), reached)
        transition.cancel()
        idle()
        goThroughAll()
        assertEquals(setOf("page", "Close Tab"), reached)
    }

    @Test
    fun theTabsUseBoth() {
        val deck = File("src/main/kotlin/com/ardia/android/ui/TabDeck.kt").readText().substringAfter("fun TabDeck(").substringBefore("\n}\n")
        assertTrue("Box(Modifier.fillMaxSize().outOfReachWhilePulled(transition)" in deck)
        assertTrue(".catchesReturningPage(transition, pull, navigation + Bar.inset + Bar.height)" in deck)
    }
}
