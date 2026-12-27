package com.ardia.android.ui

import android.app.Application
import android.os.Looper
import android.view.MotionEvent
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.hapticfeedback.HapticFeedback
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import java.time.Duration
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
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
class BarGestureEndsTest {
    @get:Rule
    val frames = ComposeFrames()

    private enum class Ends { BAR_LEAVES, SYSTEM_TAKES_THE_TOUCH, ANOTHER_PULL_TAKES_OVER, FINGER_LIFTS }

    private val still = object : HapticFeedback {
        override fun performHapticFeedback(hapticFeedbackType: HapticFeedbackType) = Unit
    }
    private val transition = DeckTransitionController().apply { placeOfPulledPage = { pulledPlace } }
    private var opened = 0
    private var stepped = 0
    private var barShown by mutableStateOf(true)
    private var pull by mutableStateOf(newPull())
    private lateinit var pager: TabSwipeController
    private lateinit var activity: ComponentActivity

    private fun newPull() = DeckPull(transition, density = 1f, still, preparePicture = { it() }, openDeck = { opened += 1 })

    private fun idle() = shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(50))

    private fun touch(action: Int, at: Long, x: Float, y: Float) {
        val event = MotionEvent.obtain(0L, at, action, x, y, 0)
        activity.window.decorView.dispatchTouchEvent(event)
        event.recycle()
    }

    private fun swipe(dx: Float, dy: Float, ends: Ends) {
        activity = Robolectric.buildActivity(ComponentActivity::class.java).setup().get()
        activity.setContent {
            pager = rememberTabSwipeController()
            if (barShown) Box(Modifier.fillMaxSize().tabSwipeGesture(pager, { stepped += 1 }, pull))
        }
        idle()
        pager.width = 320f
        pager.right = pulledPlace.tab
        touch(MotionEvent.ACTION_DOWN, 0L, 160f, 300f)
        for (step in 1..5) touch(MotionEvent.ACTION_MOVE, step * 16L, 160f + dx * step / 5, 300f + dy * step / 5)
        assertEquals("the page is in the hand", dy != 0f, transition.active?.phase == DeckTransitionPhase.PullingDeck)
        assertEquals("the pager is in the hand", dx != 0f, pager.dragging)
        when (ends) {
            Ends.BAR_LEAVES -> barShown = false
            Ends.SYSTEM_TAKES_THE_TOUCH -> touch(MotionEvent.ACTION_CANCEL, 96L, 160f + dx, 300f + dy)
            Ends.ANOTHER_PULL_TAKES_OVER -> {
                pull = newPull()
                idle()
                touch(MotionEvent.ACTION_CANCEL, 96L, 160f + dx, 300f + dy)
            }
            Ends.FINGER_LIFTS -> touch(MotionEvent.ACTION_UP, 96L, 160f + dx, 300f + dy)
        }
        idle()
    }

    private fun aSwipeUpGivesThePageBack(ends: Ends) {
        swipe(0f, -150f, ends)
        assertEquals(DeckTransitionPhase.ReturningToPage, transition.active?.phase)
        assertEquals(0, opened)
    }

    @Test
    fun aSwipeUpGivesThePageBackWhenTheBarLeaves() = aSwipeUpGivesThePageBack(Ends.BAR_LEAVES)

    @Test
    fun aSwipeUpGivesThePageBackWhenTheSystemTakesTheTouch() = aSwipeUpGivesThePageBack(Ends.SYSTEM_TAKES_THE_TOUCH)

    @Test
    fun aSwipeUpGivesThePageBackWhenAnotherPullTakesOver() {
        aSwipeUpGivesThePageBack(Ends.ANOTHER_PULL_TAKES_OVER)
        pull.begin()
        pull.by(100f)
        assertEquals("the other pull has the page", DeckTransitionPhase.PullingDeck, transition.active?.phase)
        pull.end()
        assertEquals(1, opened)
    }

    @Test
    fun aSwipeUpStillOpensTheTabsWhenTheFingerLifts() {
        swipe(0f, -150f, Ends.FINGER_LIFTS)
        assertEquals(1, opened)
        assertTrue(transition.isPulled)
    }

    @Test
    fun aSidewaysSwipeStillChangesTabsWhenTheFingerLifts() {
        swipe(-150f, 0f, Ends.FINGER_LIFTS)
        repeat(40) { idle() }
        assertEquals(1, stepped)
    }

    private fun aSidewaysSwipeLetsGoOfTheTabs(ends: Ends) {
        swipe(-150f, 0f, ends)
        repeat(40) { idle() }
        assertFalse(pager.dragging)
        assertEquals(0f, pager.offset.value, 0.5f)
        assertEquals(0, stepped)
    }

    @Test
    fun aSidewaysSwipeLetsGoOfTheTabsWhenTheBarLeaves() = aSidewaysSwipeLetsGoOfTheTabs(Ends.BAR_LEAVES)

    @Test
    fun aSidewaysSwipeLetsGoOfTheTabsWhenTheSystemTakesTheTouch() = aSidewaysSwipeLetsGoOfTheTabs(Ends.SYSTEM_TAKES_THE_TOUCH)
}
