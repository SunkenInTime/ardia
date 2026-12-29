package com.ardia.phone

import android.view.View
import android.view.animation.LinearInterpolator

internal interface CoverSurface {
    fun find(nativeId: String): View?
}

internal class CoverHandOver(private val surface: CoverSurface, private val onHidden: (found: Boolean, cover: String, document: Long) -> Unit) {
    private var fading: View? = null

    var nativeId: String? = null
        private set
    var handedOver = false
        private set

    fun cover(id: String?) {
        if (id == nativeId) return
        val previous = fading
        fading = null
        previous?.animate()?.cancel()
        if (previous != null) previous.alpha = 1f
        nativeId = id
        handedOver = false
    }

    fun pageDrawn(document: Long) {
        val id = nativeId ?: return
        if (handedOver) return
        val view = surface.find(id)
        if (view == null) {
            onHidden(false, id, document)
            return
        }
        handedOver = true
        if (id.startsWith(DESTINATION_PREFIX)) {
            fading = view
            view.animate()
                .alpha(0f)
                .withLayer()
                .setDuration(DESTINATION_FADE_MS)
                .setInterpolator(LinearInterpolator())
                .withEndAction {
                    if (fading !== view || nativeId != id) return@withEndAction
                    fading = null
                    hide(view, id, document)
                }
                .start()
        } else {
            hide(view, id, document)
        }
    }

    private fun hide(view: View, id: String, document: Long) {
        view.visibility = View.INVISIBLE
        onHidden(true, id, document)
    }

    private companion object {
        const val DESTINATION_PREFIX = "destinationCover-"
        const val DESTINATION_FADE_MS = 100L
    }
}
