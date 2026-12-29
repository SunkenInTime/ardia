package com.ardia.phone

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PageFitTest {
    private val page = PageFit.Viewport(document = 1, widthPx = 1080)

    private fun fit() = PageFit().apply { enter(page) }

    @Test
    fun aPageNoTallerThanTheWebViewFitsAndClearsTheBar() {
        val fit = fit()
        fit.measure(contentPx = 2400, fullPx = 2400, fittedPx = 2175)
        assertTrue(fit.isFitted)
        fit.measure(contentPx = 2175, fullPx = 2400, fittedPx = 2175)
        assertTrue(fit.isFitted)
        assertEquals(75.0, PageFit.bottom(obscured = 0.0, fitted = 75.0, fits = true), 0.0)
    }

    @Test
    fun aScrollingPageRunsUnderTheCollapsingBar() {
        val fit = fit()
        fit.measure(contentPx = 6000, fullPx = 2400, fittedPx = 2175)
        assertFalse(fit.isFitted)
        assertEquals(0.0, PageFit.bottom(obscured = 0.0, fitted = 75.0, fits = false), 0.0)
    }

    @Test
    fun contentAddedUnderAFittedPageThatMakesItScrollReleasesTheRoom() {
        val fit = fit()
        fit.measure(contentPx = 2400, fullPx = 2400, fittedPx = 2175)
        fit.measure(contentPx = 2295, fullPx = 2400, fittedPx = 2175)
        assertFalse(fit.isFitted)
        fit.measure(contentPx = 2520, fullPx = 2400, fittedPx = 2175)
        assertFalse(fit.isFitted)
    }

    @Test
    fun aResponsivePageThatGrowsWhenItsViewportShrinksSettlesFittedInsteadOfFlippingForever() {
        val fit = fit()
        fit.measure(contentPx = 2400, fullPx = 2400, fittedPx = 2175)
        assertTrue(fit.isFitted)
        fit.measure(contentPx = 2475, fullPx = 2400, fittedPx = 2175)
        assertFalse(fit.isFitted)
        fit.measure(contentPx = 2400, fullPx = 2400, fittedPx = 2175)
        assertTrue(fit.isFitted)
        repeat(4) {
            fit.measure(contentPx = 2475, fullPx = 2400, fittedPx = 2175)
            assertTrue(fit.isFitted)
            fit.measure(contentPx = 2400, fullPx = 2400, fittedPx = 2175)
            assertTrue(fit.isFitted)
        }
    }

    @Test
    fun aSettledPageStillReleasesTheRoomWhenItsContentGrowsPastTheHeightThatSettledIt() {
        val fit = fit()
        fit.measure(contentPx = 2400, fullPx = 2400, fittedPx = 2175)
        fit.measure(contentPx = 2475, fullPx = 2400, fittedPx = 2175)
        fit.measure(contentPx = 2400, fullPx = 2400, fittedPx = 2175)
        fit.measure(contentPx = 2475, fullPx = 2400, fittedPx = 2175)
        assertTrue(fit.isFitted)
        fit.measure(contentPx = 3000, fullPx = 2400, fittedPx = 2175)
        assertFalse(fit.isFitted)
        fit.measure(contentPx = 3225, fullPx = 2400, fittedPx = 2175)
        assertFalse(fit.isFitted)
    }

    @Test
    fun aNewDocumentOrANewWidthMeasuresAgainFromScratch() {
        val fit = fit()
        fit.measure(contentPx = 2400, fullPx = 2400, fittedPx = 2175)
        fit.enter(PageFit.Viewport(document = 2, widthPx = 1080))
        assertFalse("a new page starts without the last page's room", fit.isFitted)
        fit.measure(contentPx = 6000, fullPx = 2400, fittedPx = 2175)
        assertFalse(fit.isFitted)
        fit.enter(PageFit.Viewport(document = 2, widthPx = 2400))
        fit.measure(contentPx = 1080, fullPx = 1080, fittedPx = 855)
        assertTrue(fit.isFitted)
        fit.forget()
        assertFalse(fit.isFitted)
    }

    @Test
    fun theTopBandAndABarThatNeverCollapsesShrinkTheHeightAPageMustFit() {
        assertEquals(2400 - 126 - 225, PageFit.pageHeight(viewPx = 2400, topPx = 126, bottomPx = 225))
        assertEquals(2400, PageFit.pageHeight(viewPx = 2400, topPx = 0, bottomPx = 0))
        assertEquals(75.0, PageFit.bottom(obscured = 75.0, fitted = 75.0, fits = true), 0.0)
        assertEquals(75.0, PageFit.bottom(obscured = 75.0, fitted = 0.0, fits = true), 0.0)
        assertEquals(75.0, PageFit.bottom(obscured = 75.0, fitted = 75.0, fits = false), 0.0)
    }

    @Test
    fun anEmptyOrUnlaidOutPageIsNotFitted() {
        val fit = fit()
        fit.measure(contentPx = 0, fullPx = 2400, fittedPx = 2175)
        assertFalse(fit.isFitted)
        fit.measure(contentPx = 2000, fullPx = 0, fittedPx = 0)
        assertFalse(fit.isFitted)
    }
}
