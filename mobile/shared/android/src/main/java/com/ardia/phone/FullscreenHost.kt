package com.ardia.phone

import android.app.Activity
import android.content.Context
import android.content.pm.ActivityInfo
import android.graphics.Color
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.widget.FrameLayout
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import com.ardia.browser.FullscreenVideo
import com.ardia.browser.PageMediaWindow

internal object FullscreenRotation {
    fun whileShowing(held: Int): Int? = if (held == ActivityInfo.SCREEN_ORIENTATION_PORTRAIT) ActivityInfo.SCREEN_ORIENTATION_FULL_USER else null
}

internal class HeldFrame(context: Context) : FrameLayout(context) {
    private val window = PageMediaWindow { super.dispatchWindowVisibilityChanged(it) }

    var gestures: FullscreenGestures? = null
    var player: FullscreenPlayerWatch? = null

    fun hold(on: Boolean) = window.hold(on)

    override fun dispatchWindowVisibilityChanged(visibility: Int) = window.changed(visibility)

    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        gestures?.observe(event)
        return super.dispatchTouchEvent(event)
    }

    override fun onInterceptTouchEvent(event: MotionEvent): Boolean = gestures?.intercepts(event) == true || super.onInterceptTouchEvent(event)

    override fun onTouchEvent(event: MotionEvent): Boolean = gestures?.handle(event) ?: super.onTouchEvent(event)
}

class FullscreenHost {
    private var shown: FullscreenVideo? = null
    private var shownPage: String? = null
    private var leftBehind: Pair<FullscreenVideo, String?>? = null
    private var frame: HeldFrame? = null
    private var activity: Activity? = null
    private var heldOrientation: Int? = null

    var onLayout: (() -> Unit)? = null
    var onChanged: ((String, Boolean) -> Unit)? = null
    var onUsage: ((String, String) -> Unit)? = null
    var onFloat: ((String) -> Boolean)? = null

    val isShowing: Boolean get() = shown != null

    fun exitShown(pageId: String) {
        if (shownPage == pageId) shown?.exit()
    }

    fun show(activity: Activity?, video: FullscreenVideo, pageId: String? = null) {
        if (shown === video) return
        hide()
        activity ?: return
        val decor = activity.window.decorView as? ViewGroup ?: return
        val holder = HeldFrame(activity).apply { setBackgroundColor(Color.BLACK) }
        holder.addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> onLayout?.invoke() }
        if (video.endsWhenTyping) {
            ViewCompat.setOnApplyWindowInsetsListener(holder) { _, insets ->
                if (insets.isVisible(WindowInsetsCompat.Type.ime())) holder.post { if (shown === video) endForTyping(activity, video) }
                insets
            }
        }
        (video.view.parent as? ViewGroup)?.removeView(video.view)
        holder.addView(video.view, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
        val usage: (String) -> Unit = { action -> pageId?.let { onUsage?.invoke(it, action) } }
        holder.gestures = FullscreenGestures(activity, holder, video.playback) { usage("gesture") }
        val float = pageId?.let { id -> { onFloat?.invoke(id) == true } }
        holder.player = FullscreenPlayerWatch(activity, holder, video.view, video.playback, holder.gestures, float) { usage("control") }
        decor.addView(holder, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
        InsetHold.fullscreenStarts()
        bars(activity, holder).run {
            systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            hide(WindowInsetsCompat.Type.systemBars())
        }
        shown = video
        shownPage = pageId
        frame = holder
        video.watchHeld(holder::hold)
        this.activity = activity
        heldOrientation = activity.requestedOrientation
        FullscreenRotation.whileShowing(activity.requestedOrientation)?.let { turning ->
            activity.requestedOrientation = turning
        }
        if (video.playback != null) usage("opened")
        pageId?.let { onChanged?.invoke(it, true) }
        if (PhoneLab.isOn) android.util.Log.i("PAGELAB", "PAGELAB fullscreen starts, in ${if (activity.resources.configuration.orientation == android.content.res.Configuration.ORIENTATION_LANDSCAPE) "landscape" else "portrait"}")
    }

    private fun endForTyping(activity: Activity, video: FullscreenVideo) {
        val decor = activity.window.decorView
        video.exit()
        decor.post { bars(activity, decor).show(WindowInsetsCompat.Type.ime()) }
    }

    fun hide(reason: String = "replaced") {
        val holder = frame
        val activity = activity
        val held = heldOrientation
        val page = shownPage
        shown?.watchHeld(null)
        shown = null
        shownPage = null
        frame = null
        this.activity = null
        heldOrientation = null
        holder ?: return
        holder.player?.release()
        holder.player = null
        if (activity != null && held != null) activity.requestedOrientation = held
        holder.gestures?.release()
        holder.gestures = null
        if (PhoneLab.isOn) {
            val turned = activity?.resources?.configuration?.orientation?.let { if (it == android.content.res.Configuration.ORIENTATION_LANDSCAPE) "landscape" else "portrait" } ?: "unknown"
            android.util.Log.i("PAGELAB", "PAGELAB fullscreen ends: $reason, in $turned")
        }
        holder.removeAllViews()
        (holder.parent as? ViewGroup)?.removeView(holder)
        activity?.let { bars(it, it.window.decorView).show(WindowInsetsCompat.Type.systemBars()) }
        InsetHold.fullscreenEnds()
        page?.let { onChanged?.invoke(it, false) }
    }

    fun leaveBehind(activity: Activity) {
        val video = shown?.takeIf { this.activity === activity } ?: return
        val page = shownPage
        hide("the activity detached")
        leftBehind = video to page
    }

    fun ended(video: FullscreenVideo?, reason: String) {
        if (video == null) return
        if (shown === video) hide(reason) else if (leftBehind?.first === video) leftBehind = null
    }

    fun showLeftBehind(activity: Activity) {
        val (video, page) = leftBehind ?: return
        leftBehind = null
        if (shown == null) show(activity, video, page) else video.exit()
    }

    fun contentRect(aspect: Double): android.graphics.Rect? {
        val holder = frame ?: return null
        val shownAt = android.graphics.Rect()
        if (!holder.getGlobalVisibleRect(shownAt) || shownAt.isEmpty) return null
        if (!aspect.isFinite() || aspect <= 0.0) return shownAt
        val width = shownAt.width()
        val height = shownAt.height()
        return if (width.toDouble() / height > aspect) {
            val fitted = (height * aspect).toInt()
            android.graphics.Rect(shownAt.left + (width - fitted) / 2, shownAt.top, shownAt.left + (width + fitted) / 2, shownAt.bottom)
        } else {
            val fitted = (width / aspect).toInt()
            android.graphics.Rect(shownAt.left, shownAt.top + (height - fitted) / 2, shownAt.right, shownAt.top + (height + fitted) / 2)
        }
    }

    private fun bars(activity: Activity, view: View) = WindowCompat.getInsetsController(activity.window, view)
}
