package com.ardia.browser

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ToneRouteTest {
    private val settled = ToneRoute.SCROLL_SETTLE_MILLIS

    @Test
    fun aPageOnScreenIsReadFromTheWindowEvenMidDrag() {
        assertEquals(CaptureRoute.WindowCopy, ToneRoute.of(windowCopyTrustworthy = true, touched = true, millisSinceScroll = 0))
        assertEquals(CaptureRoute.WindowCopy, ToneRoute.of(windowCopyTrustworthy = true, touched = false, millisSinceScroll = settled))
    }

    @Test
    fun aPageTheWindowCannotShowIsDrawnOnlyOnceItIsStill() {
        assertEquals(CaptureRoute.ViewDraw, ToneRoute.of(windowCopyTrustworthy = false, touched = false, millisSinceScroll = settled))
    }

    @Test
    fun theLivePageIsNeverDrawnWhileAFingerIsOnIt() {
        assertNull(ToneRoute.of(windowCopyTrustworthy = false, touched = true, millisSinceScroll = 10_000))
    }

    @Test
    fun theLivePageIsNeverDrawnWhileItIsStillScrolling() {
        assertNull(ToneRoute.of(windowCopyTrustworthy = false, touched = false, millisSinceScroll = 0))
        assertNull(ToneRoute.of(windowCopyTrustworthy = false, touched = false, millisSinceScroll = settled - 1))
    }
}
