package com.ardia.phone

import android.app.Activity
import android.os.Looper
import android.os.SystemClock
import android.view.MotionEvent
import android.view.View
import android.widget.FrameLayout
import com.ardia.browser.Page
import com.ardia.browser.PageState
import com.ardia.browser.TouchScrollers
import com.ardia.browsing.PullToRefreshRules
import java.lang.reflect.Proxy
import java.time.Duration
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class PullGestureTest {
    private val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
    private val owner = FrameLayout(activity).also(activity::setContentView)
    private val content = View(activity).also(owner::addView)
    private val density = activity.resources.displayMetrics.density
    private var reloads = 0
    private val state = MutableStateFlow(PageState(url = "https://example.com", title = "Example"))
    private val view = MutableStateFlow<View?>(content)
    private val page = Proxy.newProxyInstance(Page::class.java.classLoader, arrayOf(Page::class.java)) { _, method, _ ->
        when (method.name) {
            "getState" -> state
            "getView" -> view
            "reload" -> { reloads++; Unit }
            "isPrivate" -> false
            else -> error(method.name)
        }
    } as Page
    private val gestures = PageGestures(owner, content).also {
        it.install()
        it.mode = SwipeMode.Off
        it.pullToRefresh = true
        it.page = page
    }
    private var downAt = SystemClock.uptimeMillis()
    private var taken = false

    private fun finger(action: Int, dp: Float, afterMillis: Long) {
        val event = MotionEvent.obtain(downAt, downAt + afterMillis, action, 200f, 100f + dp * density, 0)
        if (taken) gestures.touch(event) else taken = gestures.intercepts(event)
        event.recycle()
    }

    private fun says(message: String) = TouchScrollers.report(content, message, downAt)

    private fun swipe(answer: String?, vararg moves: Pair<Float, Long>) {
        downAt = SystemClock.uptimeMillis()
        taken = false
        finger(MotionEvent.ACTION_DOWN, 0f, 0)
        says("touchScroller:000")
        moves.forEachIndexed { index, (dp, at) ->
            finger(MotionEvent.ACTION_MOVE, dp, at)
            if (index == 0 && answer != null) says("touchKept:$answer")
        }
        finger(MotionEvent.ACTION_UP, moves.last().first, moves.last().second)
    }

    private val triggerPullDp = PullToRefreshRules.TRIGGER_DP / (1f - PullToRefreshRules.TRIGGER_DP / PullToRefreshRules.LIMIT_DP)

    @Test
    fun theMoveThatTakesThePullCountsTooSoAJerkySwipeStillReloads() {
        swipe("0", 20f to 20L, 240f to 40L)
        assertEquals(1, reloads)
    }

    @Test
    fun waitingForThePageDoesNotMakeTheSwipeLonger() {
        val needed = 20f + triggerPullDp
        swipe("0", 20f to 10L, 60f to 30L, needed + 1f to 60L)
        assertEquals(1, reloads)
    }

    @Test
    fun aShorterSwipeStillDoesNotReload() {
        val needed = 20f + triggerPullDp
        swipe("0", 20f to 10L, 60f to 30L, needed - 2f to 60L)
        assertEquals(0, reloads)
    }

    @Test
    fun aModerateDownwardSwipeDoesNotReload() {
        swipe("0", 20f to 10L, 146f to 60L)
        assertEquals(0, reloads)
    }

    @Test
    fun aPageThatNeverAnswersReloadsOnceTheWaitIsOver() {
        swipe(null, 20f to 10L, 120f to 150L, 240f to 10L + PageDragDecision.REPORT_WAIT_MILLIS)
        assertEquals(1, reloads)
    }

    private fun flickThen(answer: String?) {
        swipe(null, 20f to 10L, 240f to 60L)
        assertEquals("nothing reloads before the page has answered", 0, reloads)
        if (answer != null) says("touchKept:$answer")
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofSeconds(1))
    }

    @Test
    fun aQuickFlickThatEndsBeforeThePageAnsweredReloadsOnceThePageLetTheTouchGo() {
        flickThen("0")
        assertEquals(1, reloads)
    }

    @Test
    fun aQuickFlickThePageKeptOrNeverAnsweredDoesNotReload() {
        flickThen("1")
        flickThen(null)
        assertEquals(0, reloads)
    }

    @Test
    fun aPageThatKeepsTheTouchIsNeverReloaded() {
        swipe("1", 20f to 10L, 120f to 150L, 240f to 400L)
        assertEquals(0, reloads)
    }
}
