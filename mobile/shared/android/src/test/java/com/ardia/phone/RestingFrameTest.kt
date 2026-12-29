package com.ardia.phone

import android.app.Activity
import android.view.View
import android.widget.FrameLayout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w400dp-h800dp-mdpi")
class RestingFrameTest {
    private val activity: Activity = Robolectric.buildActivity(Activity::class.java).setup().get()

    private fun laidOutPage(): Pair<FrameLayout, View> {
        val pager = FrameLayout(activity)
        val page = View(activity)
        pager.addView(page, FrameLayout.LayoutParams(400, 800))
        activity.setContentView(pager, FrameLayout.LayoutParams(400, 800))
        pager.measure(View.MeasureSpec.makeMeasureSpec(400, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(800, View.MeasureSpec.EXACTLY))
        pager.layout(0, 0, 400, 800)
        return pager to page
    }

    @Test
    fun aPageSwipedAsideStillReportsWhereItRestsSoItsPictureIsPlacedAtRest() {
        val (pager, page) = laidOutPage()
        val atRest = RestingFrame.inWindow(page)!!
        pager.translationX = 133f
        pager.scaleX = 0.9f
        pager.scaleY = 0.9f
        assertEquals(atRest, RestingFrame.inWindow(page))
        assertTrue("moved on screen", RestingFrame.shown(page) != atRest)
    }

    @Test
    fun aDrawnPictureIsSettledWhenThePageDidNotMoveInItsLayoutEvenMidSwipe() {
        val resting = Frame(0.0, 0.0, 400.0, 800.0)
        val swiped = Frame(16.0, 4.0, 400.0, 800.0)
        assertTrue(RestingFrame.settled(drawn = true, resting, resting, swiped, swiped))
        assertFalse("a window copy reads the screen, so it needs the page at rest", RestingFrame.settled(drawn = false, resting, resting, swiped, swiped))
        assertTrue(RestingFrame.settled(drawn = false, resting, resting, resting, resting))
        assertFalse("relaid out during the capture", RestingFrame.settled(drawn = true, resting, resting.copy(y = 24.0), resting, resting))
        assertFalse("no page view", RestingFrame.settled(drawn = true, null, null, null, null))
    }

    @Test
    fun aParkedPictureFitsOnlyAPageTheSameSizeAsTheShownOne() {
        val host = Frame(0.0, 24.0, 400.0, 700.0)
        assertTrue(PagedSize.matches(host, 800, 1400, 2f))
        assertFalse(PagedSize.matches(host, 800, 1500, 2f))
        assertFalse(PagedSize.matches(host, 0, 0, 2f))
    }
}
