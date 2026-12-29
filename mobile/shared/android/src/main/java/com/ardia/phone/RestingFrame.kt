package com.ardia.phone

import android.view.View

internal data class Frame(val x: Double, val y: Double, val width: Double, val height: Double) {
    fun payload(): Map<String, Double> = mapOf("x" to x, "y" to y, "width" to width, "height" to height)
}

internal object RestingFrame {
    fun inWindow(view: View): Frame? {
        if (!view.isAttachedToWindow || view.width <= 0 || view.height <= 0) return null
        var x = view.left
        var y = view.top
        var parent = view.parent
        while (parent is View) {
            x -= parent.scrollX
            y -= parent.scrollY
            if (parent.parent is View) {
                x += parent.left
                y += parent.top
            }
            parent = parent.parent
        }
        val density = view.resources.displayMetrics.density.toDouble()
        return Frame(x / density, y / density, view.width / density, view.height / density)
    }

    fun shown(view: View): Frame? {
        if (!view.isAttachedToWindow) return null
        val at = IntArray(2)
        view.getLocationInWindow(at)
        val density = view.resources.displayMetrics.density.toDouble()
        return Frame(at[0] / density, at[1] / density, view.width / density, view.height / density)
    }

    fun settled(drawn: Boolean, restingAtStart: Frame?, restingAtEnd: Frame?, shownAtStart: Frame?, shownAtEnd: Frame?): Boolean {
        if (restingAtStart == null || restingAtStart != restingAtEnd) return false
        if (drawn) return true
        return shownAtStart == restingAtStart && shownAtEnd == restingAtEnd
    }
}

internal object PagedSize {
    fun matches(frame: Frame, width: Int, height: Int, density: Float): Boolean =
        width > 0 && height > 0 && kotlin.math.abs(frame.width * density - width) < 1.0 && kotlin.math.abs(frame.height * density - height) < 1.0
}
