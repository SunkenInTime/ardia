package com.ardia.phone

import android.app.Activity
import android.content.Context
import android.media.AudioManager
import android.provider.Settings
import android.view.GestureDetector
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.widget.FrameLayout
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.ComposeView
import androidx.compose.ui.platform.ViewCompositionStrategy
import androidx.compose.ui.unit.dp
import com.ardia.browser.FullscreenPlayback
import com.ardia.browser.PageMediaSessionHub
import com.ardia.browser.VideoClock
import com.ardia.design.ArdiaSymbols
import com.ardia.design.ArdiaType
import com.ardia.design.FrostedStyle
import com.ardia.design.LocalArdiaDarkTheme
import com.ardia.design.Motion
import com.ardia.design.Radius
import com.ardia.design.Spacing
import com.ardia.design.bold
import com.ardia.design.monospacedDigits
import kotlin.math.abs
import kotlin.math.roundToInt

internal object VideoGestureMath {
    const val EDGE_DP = 32f
    const val SIDE_SHARE = 0.4f
    const val VERTICAL_TRAVEL_SHARE = 0.8f
    const val SHORTEST_SEEK_SPAN = 30.0
    const val LONGEST_SEEK_SPAN = 180.0
    const val DIMMEST = 0.01f

    enum class Side { Start, Middle, End }

    fun side(x: Float, width: Int): Side = when {
        width <= 0 -> Side.Middle
        x < width * SIDE_SHARE -> Side.Start
        x > width * (1 - SIDE_SHARE) -> Side.End
        else -> Side.Middle
    }

    fun level(start: Float, travelled: Float, height: Int): Float {
        if (height <= 0) return start
        return (start + travelled / (height * VERTICAL_TRAVEL_SHARE)).coerceIn(0f, 1f)
    }

    fun seekSpan(duration: Double): Double = duration.coerceIn(SHORTEST_SEEK_SPAN, LONGEST_SEEK_SPAN)

    fun seekTarget(from: Double, duration: Double, travelled: Float, width: Int): Double {
        if (width <= 0) return from
        return (from + travelled / width * seekSpan(duration)).coerceIn(0.0, duration)
    }

    fun time(seconds: Double): String {
        val whole = seconds.coerceAtLeast(0.0).roundToInt()
        val hours = whole / 3600
        val minutes = whole % 3600 / 60
        val rest = whole % 60
        return if (hours > 0) "%d:%02d:%02d".format(hours, minutes, rest) else "%d:%02d".format(minutes, rest)
    }

    fun change(seconds: Double): String = (if (seconds < 0) "−" else "+") + time(abs(seconds))
}

internal data class GestureHudLine(val symbol: ImageVector?, val title: String, val detail: String?, val fraction: Float?)

internal class GestureHudState {
    var line by mutableStateOf<GestureHudLine?>(null)
    var shown by mutableStateOf(false)
}

internal fun gestureHudLayer(context: Context, state: GestureHudState): ComposeView = ComposeView(context).apply {
    setViewCompositionStrategy(ViewCompositionStrategy.DisposeOnDetachedFromWindow)
    isClickable = false
    isFocusable = false
    importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
    setContent {
        CompositionLocalProvider(LocalArdiaDarkTheme provides true) { GestureHud(state) }
    }
}

@Composable
private fun GestureHud(state: GestureHudState) {
    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        AnimatedVisibility(state.shown, enter = fadeIn(Motion.surfaceFade.spec()), exit = fadeOut(Motion.surfaceFade.spec())) {
            val line = state.line ?: return@AnimatedVisibility
            Column(
                Modifier
                    .widthIn(min = 128.dp)
                    .clip(RoundedCornerShape(Radius.card))
                    .background(FrostedStyle.thin.fallback.current)
                    .padding(horizontal = Spacing.large, vertical = Spacing.page),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(Spacing.hairline),
            ) {
                line.symbol?.let { Icon(it, null, Modifier.size(26.dp), tint = Color.White) }
                Text(line.title, style = ArdiaType.title3.bold.monospacedDigits, color = Color.White)
                line.detail?.let { Text(it, style = ArdiaType.footnote.monospacedDigits, color = Color.White.copy(alpha = 0.75f)) }
                line.fraction?.let { fraction ->
                    Box(Modifier.padding(top = Spacing.tight).width(160.dp).height(4.dp).clip(RoundedCornerShape(2.dp)).background(Color.White.copy(alpha = 0.3f))) {
                        Box(Modifier.fillMaxHeight().fillMaxWidth(fraction.coerceIn(0f, 1f)).background(Color.White))
                    }
                }
            }
        }
    }
}

internal class FullscreenGestures(private val activity: Activity, private val frame: FrameLayout, private val playback: FullscreenPlayback?, private val used: () -> Unit = {}) {
    private enum class Mode { Brightness, Volume, Seek }

    private val density = activity.resources.displayMetrics.density
    private val slop = ViewConfiguration.get(activity).scaledTouchSlop
    private val edge = VideoGestureMath.EDGE_DP * density
    private val audio = activity.getSystemService(AudioManager::class.java)
    private val hud = GestureHudState()
    private var hudLayer: ComposeView? = null
    private val brightnessBefore = activity.window.attributes.screenBrightness
    private val hideHud = Runnable { hud.shown = false }
    var enabled = true
    var blocked: ((Float, Float) -> Boolean)? = null
    private var downX = 0f
    private var downY = 0f
    private var tracking = false
    private var mode: Mode? = null
    private var startLevel = 0f
    private var seekFrom: VideoClock? = null
    private var seekTarget = 0.0
    private var tapping = false
    private val taps = GestureDetector(activity, object : GestureDetector.SimpleOnGestureListener() {
        override fun onDoubleTap(event: MotionEvent): Boolean {
            doubleTapped(event.x)
            return false
        }
    })

    fun observe(event: MotionEvent) {
        if (event.actionMasked == MotionEvent.ACTION_DOWN) tapping = enabled && !nearEdge(event.x, event.y) && blocked?.invoke(event.x, event.y) != true
        if (!enabled || !tapping || mode != null || event.actionMasked == MotionEvent.ACTION_POINTER_DOWN) {
            tapping = false
            val cancel = MotionEvent.obtain(event)
            cancel.action = MotionEvent.ACTION_CANCEL
            taps.onTouchEvent(cancel)
            cancel.recycle()
            return
        }
        taps.onTouchEvent(event)
    }

    fun intercepts(event: MotionEvent): Boolean {
        if (!enabled) return false
        track(event)
        return mode != null
    }

    fun handle(event: MotionEvent): Boolean {
        if (!enabled) return false
        track(event)
        return tracking || mode != null
    }

    fun announceSkip(forward: Boolean, seconds: Int) {
        flash(GestureHudLine(if (forward) ArdiaSymbols.forwardFill else ArdiaSymbols.backwardFill, "${seconds}s", null, null))
    }

    fun release() {
        frame.removeCallbacks(hideHud)
        hudLayer?.let(frame::removeView)
        hudLayer = null
        setBrightness(brightnessBefore)
    }

    private fun track(event: MotionEvent) {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                downX = event.x
                downY = event.y
                mode = null
                tracking = !nearEdge(event.x, event.y) && blocked?.invoke(event.x, event.y) != true
            }
            MotionEvent.ACTION_MOVE -> if (tracking) {
                if (mode == null) mode = decide(event)
                mode?.let { moved(it, event) }
            }
            MotionEvent.ACTION_POINTER_DOWN -> finish()
            MotionEvent.ACTION_UP -> {
                if (mode == Mode.Seek) commitSeek() else if (mode != null) used()
                finish()
            }
            MotionEvent.ACTION_CANCEL -> finish()
        }
    }

    private fun nearEdge(x: Float, y: Float): Boolean =
        x < edge || x > frame.width - edge || y < edge || y > frame.height - edge

    private fun decide(event: MotionEvent): Mode? {
        val dx = event.x - downX
        val dy = event.y - downY
        if (abs(dy) > slop && abs(dy) > abs(dx) * 1.2f) {
            return when (VideoGestureMath.side(downX, frame.width)) {
                VideoGestureMath.Side.Start -> Mode.Brightness.also { startLevel = currentBrightness() }
                VideoGestureMath.Side.End -> Mode.Volume.takeIf { audio != null && !audio.isVolumeFixed }?.also { startLevel = currentVolume() }
                VideoGestureMath.Side.Middle -> null
            }
        }
        if (abs(dx) > slop && abs(dx) > abs(dy) * 1.2f) {
            val clock = playback?.clock()?.takeIf { (it.duration ?: 0.0) > 0.0 } ?: return null
            seekFrom = clock
            seekTarget = clock.position
            return Mode.Seek
        }
        return null
    }

    private fun moved(mode: Mode, event: MotionEvent) {
        frame.removeCallbacks(hideHud)
        when (mode) {
            Mode.Brightness -> {
                val level = VideoGestureMath.level(startLevel, downY - event.y, frame.height)
                setBrightness(level.coerceAtLeast(VideoGestureMath.DIMMEST))
                show(GestureHudLine(ArdiaSymbols.sunMaxFill, "${(level * 100).roundToInt()}%", "Brightness", level))
                lab("brightness ${(level * 100).roundToInt()}")
            }
            Mode.Volume -> {
                val level = VideoGestureMath.level(startLevel, downY - event.y, frame.height)
                val step = setVolume(level)
                show(GestureHudLine(if (step == 0) ArdiaSymbols.speakerSlashFill else ArdiaSymbols.speakerWave2Fill, "${(level * 100).roundToInt()}%", "Volume", level))
                lab("volume $step")
            }
            Mode.Seek -> {
                val from = seekFrom ?: return
                val duration = from.duration ?: return
                seekTarget = VideoGestureMath.seekTarget(from.position, duration, event.x - downX, frame.width)
                show(
                    GestureHudLine(
                        if (seekTarget < from.position) ArdiaSymbols.backwardFill else ArdiaSymbols.forwardFill,
                        "${VideoGestureMath.time(seekTarget)} / ${VideoGestureMath.time(duration)}",
                        VideoGestureMath.change(seekTarget - from.position),
                        (seekTarget / duration).toFloat(),
                    ),
                )
            }
        }
    }

    private fun commitSeek() {
        val sent = playback?.seek(seekTarget) == true
        if (sent) used()
        lab("seek ${seekTarget.roundToInt()} sent=$sent")
    }

    private fun doubleTapped(x: Float) {
        val skip = PageMediaSessionHub.skipSeconds.toDouble()
        val forward = when (VideoGestureMath.side(x, frame.width)) {
            VideoGestureMath.Side.Start -> false
            VideoGestureMath.Side.End -> true
            VideoGestureMath.Side.Middle -> return
        }
        val sent = playback?.skip(if (forward) skip else -skip) == true
        lab("skip ${if (forward) "+" else "-"}${skip.roundToInt()} sent=$sent")
        if (sent) {
            used()
            announceSkip(forward, skip.roundToInt())
        }
    }

    private fun show(line: GestureHudLine) {
        if (hudLayer == null) hudLayer = gestureHudLayer(activity, hud).also { frame.addView(it, FrameLayout.LayoutParams(FrameLayout.LayoutParams.MATCH_PARENT, FrameLayout.LayoutParams.MATCH_PARENT)) }
        hudLayer?.bringToFront()
        hud.line = line
        hud.shown = true
    }

    private fun flash(line: GestureHudLine) {
        frame.removeCallbacks(hideHud)
        show(line)
        frame.postDelayed(hideHud, HUD_LINGER_MS)
    }

    private fun finish() {
        if (mode != null) frame.postDelayed(hideHud, HUD_LINGER_MS)
        mode = null
        tracking = false
        seekFrom = null
    }

    private fun currentBrightness(): Float {
        val set = activity.window.attributes.screenBrightness
        if (set >= 0f) return set
        val system = runCatching { Settings.System.getInt(activity.contentResolver, Settings.System.SCREEN_BRIGHTNESS) }.getOrDefault(128)
        return (system / 255f).coerceIn(VideoGestureMath.DIMMEST, 1f)
    }

    private fun setBrightness(level: Float) {
        val attributes = activity.window.attributes
        if (attributes.screenBrightness == level) return
        attributes.screenBrightness = level
        activity.window.attributes = attributes
    }

    private fun currentVolume(): Float {
        val audio = audio ?: return 0f
        val most = audio.getStreamMaxVolume(AudioManager.STREAM_MUSIC).coerceAtLeast(1)
        return audio.getStreamVolume(AudioManager.STREAM_MUSIC) / most.toFloat()
    }

    private fun setVolume(level: Float): Int {
        val audio = audio ?: return 0
        val most = audio.getStreamMaxVolume(AudioManager.STREAM_MUSIC)
        val step = (level * most).roundToInt().coerceIn(0, most)
        if (step != audio.getStreamVolume(AudioManager.STREAM_MUSIC)) runCatching { audio.setStreamVolume(AudioManager.STREAM_MUSIC, step, 0) }
        return step
    }

    private fun lab(line: String) {
        if (PhoneLab.isOn) android.util.Log.i("PAGELAB", "PAGELAB video gesture $line")
    }

    private companion object {
        const val HUD_LINGER_MS = 700L
    }
}
