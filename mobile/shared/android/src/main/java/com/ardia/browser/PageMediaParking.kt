package com.ardia.browser

import android.app.Activity
import android.content.Context
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.widget.FrameLayout

internal class PageMediaParking(private val activity: () -> Activity?, private val size: () -> Pair<Int, Int>?) {
    private class Lot(context: Context) : FrameLayout(context) {
        init {
            alpha = 0f
            isClickable = false
            isFocusable = false
            descendantFocusability = ViewGroup.FOCUS_BLOCK_DESCENDANTS
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        }

        override fun dispatchTouchEvent(event: MotionEvent): Boolean = false
    }

    private var lot: Lot? = null

    companion object {
        fun watch(view: View, moved: () -> Unit) {
            view.addOnAttachStateChangeListener(object : View.OnAttachStateChangeListener {
                override fun onViewAttachedToWindow(view: View) = moved()

                override fun onViewDetachedFromWindow(view: View) = moved()
            })
        }
    }

    fun holds(view: View): Boolean = lot != null && view.parent === lot

    fun park(view: View): Boolean {
        if (view.isAttachedToWindow) return false
        val owner = activity()?.takeUnless { it.isFinishing || it.isDestroyed } ?: return false
        val decor = owner.window?.decorView as? ViewGroup ?: return false
        val (width, height) = size() ?: (decor.width to decor.height)
        if (width <= 0 || height <= 0) return false
        val parking = lot?.takeIf { it.parent === decor } ?: Lot(owner).also { made ->
            lot?.let(::clear)
            lot = made
            decor.addView(made, 0, FrameLayout.LayoutParams(width, height))
        }
        (view.parent as? ViewGroup)?.removeView(view)
        parking.addView(view, FrameLayout.LayoutParams(width, height))
        return true
    }

    fun release(view: View) {
        val parking = lot ?: return
        if (view.parent !== parking) return
        parking.removeView(view)
        if (parking.childCount == 0) clear(parking)
    }

    fun leave(owner: Context) {
        val parking = lot ?: return
        if (parking.context !== owner) return
        clear(parking)
    }

    private fun clear(parking: Lot) {
        parking.removeAllViews()
        (parking.parent as? ViewGroup)?.removeView(parking)
        if (lot === parking) lot = null
    }
}
