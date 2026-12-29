package com.ardia.phone

internal class PageFit {
    data class Viewport(val document: Long, val widthPx: Int)

    var isFitted = false
        private set
    private var viewport: Viewport? = null
    private var released = false
    private var settled = false
    private var overflowPx = 0

    fun enter(viewport: Viewport) {
        if (viewport == this.viewport) return
        this.viewport = viewport
        isFitted = false
        released = false
        settled = false
        overflowPx = 0
    }

    fun forget() {
        viewport = null
        isFitted = false
        released = false
        settled = false
        overflowPx = 0
    }

    fun measure(contentPx: Int, fullPx: Int, fittedPx: Int) {
        if (contentPx <= 0 || fullPx <= 0) return
        if (isFitted) {
            if (contentPx <= (if (settled) maxOf(overflowPx, fittedPx) else fittedPx) + TOLERANCE_PX) return
            isFitted = false
            released = true
            settled = false
            overflowPx = contentPx
        } else if (contentPx <= fullPx + TOLERANCE_PX) {
            isFitted = true
            settled = released
        }
    }

    companion object {
        const val TOLERANCE_PX = 1

        fun pageHeight(viewPx: Int, topPx: Int, bottomPx: Int): Int {
            val bands = PageBands.frame(viewPx, topPx, bottomPx)
            return viewPx - bands.top - bands.bottom
        }

        fun bottom(obscured: Double, fitted: Double, fits: Boolean): Double = if (fits) maxOf(obscured, fitted) else obscured
    }
}
