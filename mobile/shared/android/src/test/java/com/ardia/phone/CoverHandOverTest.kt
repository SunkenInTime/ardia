package com.ardia.phone

import android.app.Activity
import android.os.Looper
import android.view.View
import java.time.Duration
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowChoreographer

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class CoverHandOverTest {
    private val activity: Activity = Robolectric.buildActivity(Activity::class.java).setup().get()
    private val card = View(activity)
    private val destination = View(activity).also(activity::setContentView)
    private val hidden = ArrayList<Triple<Boolean, String, Long>>()

    private val surface = object : CoverSurface {
        override fun find(nativeId: String): View? = when (nativeId) {
            "openingCard" -> card
            "destinationCover-1", "destinationCover-2" -> destination
            else -> null
        }
    }

    private val handOver = CoverHandOver(surface) { found, cover, document -> hidden += Triple(found, cover, document) }

    @Test
    fun theCardIsHiddenInTheFrameThePageReportsDrawnNamingItsCoverAndDocument() {
        handOver.cover("openingCard")
        handOver.pageDrawn(4)
        assertEquals(View.INVISIBLE, card.visibility)
        assertEquals(listOf(Triple(true, "openingCard", 4L)), hidden)
        handOver.pageDrawn(5)
        assertEquals("once", 1, hidden.size)
    }

    @Test
    fun nothingButADrawnPageHidesTheCoverHoweverLongItTakes() {
        handOver.cover("openingCard")
        assertEquals(View.VISIBLE, card.visibility)
        assertTrue(hidden.isEmpty())
        assertFalse(handOver.handedOver)
    }

    @Test
    fun anOpenCancelledFirstHidesNothing() {
        handOver.cover("openingCard")
        handOver.cover(null)
        handOver.pageDrawn(1)
        assertEquals(View.VISIBLE, card.visibility)
        assertTrue(hidden.isEmpty())
    }

    @Test
    fun withoutACoverNothingHides() {
        handOver.pageDrawn(1)
        assertTrue(hidden.isEmpty())
    }

    @Test
    fun aCoverThatIsntMountedYetIsReportedNotFoundAndStillWaitsForItsView() {
        handOver.cover("gone")
        handOver.pageDrawn(2)
        assertEquals(listOf(Triple(false, "gone", 2L)), hidden)
        assertFalse(handOver.handedOver)
        handOver.cover("openingCard")
        handOver.pageDrawn(3)
        assertEquals(Triple(true, "openingCard", 3L), hidden.last())
        assertTrue(handOver.handedOver)
    }

    @Test
    fun aNewCoverWaitsForItsOwnPageAgain() {
        handOver.cover("openingCard")
        handOver.pageDrawn(1)
        handOver.cover("next")
        assertFalse(handOver.handedOver)
    }

    @Test
    fun aDeckCoverStaysVisibleUntilTheFadeFinishes() {
        handOver.cover("destinationCover-1")
        handOver.pageDrawn(3)
        handOver.pageDrawn(4)
        assertEquals(View.VISIBLE, destination.visibility)
        assertTrue(hidden.isEmpty())
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(250))
        assertEquals(View.INVISIBLE, destination.visibility)
        assertEquals(listOf(Triple(true, "destinationCover-1", 3L)), hidden)
    }

    @Test
    fun replacingAFadingDeckCoverKeepsTheNewCoverVisibleUntilItsOwnDraw() {
        ShadowChoreographer.setPaused(true)
        ShadowChoreographer.setFrameDelay(Duration.ofMillis(16))
        val main = shadowOf(Looper.getMainLooper())
        handOver.cover("destinationCover-1")
        handOver.pageDrawn(2)
        repeat(3) { main.idleFor(Duration.ofMillis(16)) }
        assertTrue(destination.alpha > 0f)
        assertTrue(destination.alpha < 1f)
        handOver.cover("destinationCover-2")
        repeat(10) { main.idleFor(Duration.ofMillis(16)) }
        assertEquals(1f, destination.alpha, 0f)
        assertEquals(View.VISIBLE, destination.visibility)
        assertTrue(hidden.isEmpty())
        handOver.pageDrawn(5)
        repeat(10) { main.idleFor(Duration.ofMillis(16)) }
        assertEquals(listOf(Triple(true, "destinationCover-2", 5L)), hidden)
    }
}
