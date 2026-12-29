package com.ardia.phone

import android.app.Activity
import android.content.pm.ActivityInfo
import android.content.res.Configuration
import android.graphics.RectF
import android.os.SystemClock
import android.view.View
import android.widget.FrameLayout
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.offset
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.unit.IntOffset
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.ComposeView
import androidx.compose.ui.platform.ViewCompositionStrategy
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.ardia.browser.FullscreenPlayback
import com.ardia.browser.PageMediaSessionHub
import com.ardia.browser.VideoClock
import com.ardia.design.ArdiaSymbols
import com.ardia.design.ArdiaType
import com.ardia.design.LocalArdiaDarkTheme
import com.ardia.design.Motion
import com.ardia.design.Spacing
import com.ardia.design.monospacedDigits
import com.ardia.design.semibold
import kotlinx.coroutines.delay
import kotlin.math.roundToInt

internal object PlayerMath {
    val SPEEDS = listOf(1.0, 1.25, 1.5, 2.0, 0.5, 0.75)

    fun nextSpeed(now: Double): Double {
        val at = SPEEDS.indexOfFirst { kotlin.math.abs(it - now) < 0.01 }
        return SPEEDS[(at + 1) % SPEEDS.size]
    }

    fun speedLabel(rate: Double): String = if (rate == rate.roundToInt().toDouble()) "%.1fx".format(rate) else "%sx".format(rate.toString().trimEnd('0'))

    fun fillScale(frameWidth: Int, frameHeight: Int, aspect: Double): Float {
        if (frameWidth <= 0 || frameHeight <= 0 || !aspect.isFinite() || aspect <= 0) return 1f
        val frame = frameWidth.toDouble() / frameHeight
        return (if (frame > aspect) frame / aspect else aspect / frame).toFloat()
    }

    fun hidesChrome(shown: Boolean, playing: Boolean, scrubbing: Boolean, now: Long, shownAt: Long): Boolean =
        shown && playing && !scrubbing && now - shownAt > SHOWN_MS

    const val SHOWN_MS = 3000L
    const val UNLOCK_SHOWN_MS = 2000L
}

internal class VideoPlayerState {
    var clock by mutableStateOf<VideoClock?>(null)
    var chrome by mutableStateOf(true)
    var locked by mutableStateOf(false)
    var unlockShown by mutableStateOf(false)
    var filled by mutableStateOf(false)
    var playing by mutableStateOf(true)
    var scrub by mutableStateOf<Float?>(null)
    var canFloat by mutableStateOf(false)
    var shownAt by mutableLongStateOf(0L)
    var unlockAt by mutableLongStateOf(0L)
    val busy = HashMap<String, RectF>()
}

internal interface VideoPlayerActions {
    fun toggle()
    fun skip(direction: Int)
    fun speed()
    fun zoom()
    fun rotate()
    fun lock()
    fun unlock()
    fun float()
    fun seek(fraction: Float)
    fun tapped()
}

internal class FullscreenPlayer(
    private val activity: Activity,
    private val frame: FrameLayout,
    private val video: View,
    private val playback: FullscreenPlayback,
    private val gestures: FullscreenGestures?,
    private val float: (() -> Boolean)?,
    private val used: () -> Unit = {},
) : VideoPlayerActions {
    private val state = VideoPlayerState()
    val view: ComposeView = ComposeView(activity).apply {
        setViewCompositionStrategy(ViewCompositionStrategy.DisposeOnDetachedFromWindow)
        setContent {
            CompositionLocalProvider(LocalArdiaDarkTheme provides true) {
                LaunchedEffect(Unit) {
                    while (true) {
                        refresh()
                        delay(TICK_MS)
                    }
                }
                VideoPlayerControls(state, this@FullscreenPlayer)
            }
        }
    }

    init {
        state.canFloat = float != null
        state.shownAt = SystemClock.uptimeMillis()
        gestures?.blocked = { x, y -> state.chrome && !state.locked && state.busy.values.any { it.contains(x, y) } }
        lab("player shown")
    }

    fun release() {
        video.scaleX = 1f
        video.scaleY = 1f
        gestures?.enabled = true
        gestures?.blocked = null
        (view.parent as? FrameLayout)?.removeView(view)
    }

    override fun tapped() {
        if (state.locked) {
            state.unlockShown = true
            state.unlockAt = SystemClock.uptimeMillis()
            return
        }
        state.chrome = !state.chrome
        if (state.chrome) state.shownAt = SystemClock.uptimeMillis()
    }

    override fun toggle() {
        used()
        val sent = if (state.playing) playback.pause() else playback.play()
        if (sent) state.playing = !state.playing
        lab("toggle playing=${state.playing} sent=$sent")
        keepShown()
    }

    override fun skip(direction: Int) {
        used()
        val seconds = PageMediaSessionHub.skipSeconds.toDouble() * direction
        if (playback.skip(seconds)) gestures?.announceSkip(direction > 0, seconds.roundToInt().let(Math::abs))
        keepShown()
    }

    override fun speed() {
        used()
        val next = PlayerMath.nextSpeed(state.clock?.rate ?: 1.0)
        val sent = playback.setRate(next)
        if (sent) state.clock = state.clock?.copy(rate = next)
        lab("speed $next sent=$sent")
        keepShown()
    }

    override fun zoom() {
        used()
        state.filled = !state.filled
        applyZoom()
        lab("zoom ${if (state.filled) "fill" else "fit"}")
        keepShown()
    }

    override fun rotate() {
        used()
        val landscape = activity.resources.configuration.orientation == Configuration.ORIENTATION_LANDSCAPE
        activity.requestedOrientation = if (landscape) ActivityInfo.SCREEN_ORIENTATION_PORTRAIT else ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        lab("rotate to ${if (landscape) "portrait" else "landscape"}")
        keepShown()
    }

    override fun lock() {
        used()
        state.locked = true
        state.unlockShown = true
        state.unlockAt = SystemClock.uptimeMillis()
        gestures?.enabled = false
        lab("locked")
    }

    override fun unlock() {
        used()
        state.locked = false
        state.unlockShown = false
        gestures?.enabled = true
        state.chrome = true
        state.shownAt = SystemClock.uptimeMillis()
        lab("unlocked")
    }

    override fun float() {
        used()
        val sent = float?.invoke() == true
        lab("float sent=$sent")
    }

    override fun seek(fraction: Float) {
        used()
        val duration = state.clock?.duration ?: return
        playback.seek(duration * fraction)
        state.scrub = null
        keepShown()
    }

    private fun keepShown() {
        state.shownAt = SystemClock.uptimeMillis()
    }

    private fun refresh() {
        view.visibility = if (activity.isInPictureInPictureMode) View.GONE else View.VISIBLE
        val now = playback.clock()
        if (now != null) {
            if (now.playing != state.playing) state.playing = now.playing
            state.clock = now
        }
        val time = SystemClock.uptimeMillis()
        if (PlayerMath.hidesChrome(state.chrome, state.playing, state.scrub != null, time, state.shownAt)) state.chrome = false
        if (state.unlockShown && state.locked && time - state.unlockAt > PlayerMath.UNLOCK_SHOWN_MS) state.unlockShown = false
        if (state.filled) applyZoom()
    }

    private fun applyZoom() {
        val scale = if (state.filled) PlayerMath.fillScale(frame.width, frame.height, state.clock?.aspect ?: 0.0) else 1f
        video.scaleX = scale
        video.scaleY = scale
    }

    private fun lab(line: String) {
        if (PhoneLab.isOn) android.util.Log.i("PAGELAB", "PAGELAB video $line")
    }

    private companion object {
        const val TICK_MS = 250L
    }
}

private val scrim = Color.Black.copy(alpha = 0.55f)
private val buttonFill = Color.Black.copy(alpha = 0.32f)
private val chipFill = Color.White.copy(alpha = 0.18f)

@Composable
private fun VideoPlayerControls(state: VideoPlayerState, actions: VideoPlayerActions) {
    Box(
        Modifier
            .fillMaxSize()
            .pointerInput(Unit) { detectTapGestures(onTap = { actions.tapped() }, onDoubleTap = { }) },
    ) {
        AnimatedVisibility(
            visible = state.chrome && !state.locked,
            enter = fadeIn(Motion.surfaceFade.spec()),
            exit = fadeOut(Motion.surfaceFade.spec()),
        ) {
            Box(Modifier.fillMaxSize()) {
                Box(Modifier.fillMaxWidth().height(120.dp).background(Brush.verticalGradient(listOf(scrim, Color.Transparent))).align(Alignment.TopCenter))
                Box(Modifier.fillMaxWidth().height(170.dp).background(Brush.verticalGradient(listOf(Color.Transparent, scrim))).align(Alignment.BottomCenter))
                Column(Modifier.fillMaxSize().safeDrawingPadding().padding(horizontal = Spacing.medium, vertical = Spacing.page)) {
                    TopBar(state, actions)
                    Box(Modifier.weight(1f).fillMaxWidth(), contentAlignment = Alignment.Center) { CenterButtons(state, actions) }
                    BottomBar(state, actions)
                }
            }
        }
        AnimatedVisibility(
            visible = state.locked && state.unlockShown,
            modifier = Modifier.align(Alignment.BottomEnd).safeDrawingPadding().padding(Spacing.large),
            enter = fadeIn(Motion.surfaceFade.spec()),
            exit = fadeOut(Motion.surfaceFade.spec()),
        ) {
            RoundButton(ArdiaSymbols.lockOpenFill, "Unlock screen", 52.dp) { actions.unlock() }
        }
    }
}

@Composable
private fun TopBar(state: VideoPlayerState, actions: VideoPlayerActions) {
    Row(Modifier.fillMaxWidth().busy(state, "top"), verticalAlignment = Alignment.CenterVertically) {
        Text(
            state.clock?.title.orEmpty(),
            Modifier.weight(1f),
            style = ArdiaType.headline,
            color = Color.White,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
        if (state.canFloat) RoundButton(ArdiaSymbols.pipEnter, "Picture in Picture", 44.dp, filled = false) { actions.float() }
    }
}

@Composable
private fun CenterButtons(state: VideoPlayerState, actions: VideoPlayerActions) {
    Row(Modifier.busy(state, "center"), horizontalArrangement = Arrangement.spacedBy(Spacing.section), verticalAlignment = Alignment.CenterVertically) {
        RoundButton(ArdiaSymbols.backwardFill, "Skip back", 52.dp) { actions.skip(-1) }
        RoundButton(if (state.playing) ArdiaSymbols.pauseFill else ArdiaSymbols.playFill, if (state.playing) "Pause" else "Play", 68.dp) { actions.toggle() }
        RoundButton(ArdiaSymbols.forwardFill, "Skip forward", 52.dp) { actions.skip(1) }
    }
}

@Composable
private fun BottomBar(state: VideoPlayerState, actions: VideoPlayerActions) {
    val clock = state.clock
    val duration = clock?.duration
    val position = state.scrub?.let { fraction -> duration?.times(fraction) } ?: clock?.position ?: 0.0
    val fraction = state.scrub ?: if (duration != null && duration > 0) (position / duration).toFloat().coerceIn(0f, 1f) else 0f
    Column(Modifier.fillMaxWidth().busy(state, "bottom")) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            TimeLabel(VideoGestureMath.time(position))
            Scrubber(
                fraction = fraction,
                enabled = duration != null,
                modifier = Modifier.weight(1f).padding(horizontal = Spacing.tight),
                onScrub = { state.scrub = it; state.shownAt = SystemClock.uptimeMillis() },
                onDone = { state.scrub?.let(actions::seek) },
            )
            TimeLabel(duration?.let(VideoGestureMath::time) ?: "LIVE")
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Spacing.small, Alignment.End), verticalAlignment = Alignment.CenterVertically) {
            RoundButton(
                if (state.filled) ArdiaSymbols.arrowDownRightAndArrowUpLeft else ArdiaSymbols.arrowUpLeftAndArrowDownRight,
                if (state.filled) "Fit video" else "Fill screen",
                44.dp,
                filled = false,
            ) { actions.zoom() }
            SpeedChip(clock?.rate ?: 1.0) { actions.speed() }
            RoundButton(ArdiaSymbols.rotateRight, "Rotate", 44.dp, filled = false) { actions.rotate() }
            RoundButton(ArdiaSymbols.lockFill, "Lock screen", 44.dp, filled = false) { actions.lock() }
        }
    }
}

@Composable
private fun Scrubber(fraction: Float, enabled: Boolean, modifier: Modifier, onScrub: (Float) -> Unit, onDone: () -> Unit) {
    var width by remember { mutableStateOf(1f) }
    val thumb = with(LocalDensity.current) { THUMB.toPx() }
    val at = fraction.coerceIn(0f, 1f)
    Box(
        modifier
            .height(32.dp)
            .onSizeChanged { width = it.width.toFloat().coerceAtLeast(1f) }
            .pointerInput(enabled) {
                if (!enabled) return@pointerInput
                detectHorizontalDragGestures(
                    onDragStart = { onScrub((it.x / width).coerceIn(0f, 1f)) },
                    onDragEnd = onDone,
                    onDragCancel = onDone,
                ) { change, _ -> onScrub((change.position.x / width).coerceIn(0f, 1f)) }
            }
            .pointerInput(enabled) {
                if (!enabled) return@pointerInput
                detectTapGestures { onScrub((it.x / width).coerceIn(0f, 1f)); onDone() }
            }
            .semantics {
                contentDescription = "Video position"
                progressBarRangeInfo = ProgressBarRangeInfo(at, 0f..1f)
                if (enabled) setProgress { target -> onScrub(target.coerceIn(0f, 1f)); onDone(); true }
            },
        contentAlignment = Alignment.CenterStart,
    ) {
        Box(Modifier.fillMaxWidth().height(4.dp).clip(RoundedCornerShape(2.dp)).background(Color.White.copy(alpha = 0.3f)))
        Box(Modifier.fillMaxWidth(at).height(4.dp).clip(RoundedCornerShape(2.dp)).background(Color.White))
        Box(Modifier.offset { IntOffset(((width - thumb) * at).roundToInt(), 0) }.size(THUMB).clip(CircleShape).background(Color.White))
    }
}

private val THUMB = 14.dp

@Composable
private fun TimeLabel(text: String) {
    Text(text, Modifier.widthIn(min = 48.dp), style = ArdiaType.footnote.monospacedDigits, color = Color.White, textAlign = TextAlign.Center)
}

@Composable
private fun SpeedChip(rate: Double, onClick: () -> Unit) {
    val label = PlayerMath.speedLabel(rate)
    Box(
        Modifier
            .width(64.dp)
            .height(32.dp)
            .clip(RoundedCornerShape(16.dp))
            .background(chipFill)
            .clickable(role = Role.Button, onClickLabel = "Change speed", onClick = onClick)
            .semantics { contentDescription = "Playback speed"; stateDescription = label },
        contentAlignment = Alignment.Center,
    ) {
        Text(label, style = ArdiaType.subheadline.semibold.monospacedDigits, color = Color.White)
    }
}

@Composable
private fun RoundButton(symbol: ImageVector, label: String, size: Dp, filled: Boolean = true, onClick: () -> Unit) {
    Box(
        Modifier
            .size(size)
            .clip(CircleShape)
            .background(if (filled) buttonFill else Color.Transparent)
            .clickable(interactionSource = remember { MutableInteractionSource() }, indication = androidx.compose.material3.ripple(bounded = true, color = Color.White), role = Role.Button, onClickLabel = label, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Icon(symbol, label, Modifier.size(size * 0.46f), tint = Color.White)
    }
}

private fun Modifier.busy(state: VideoPlayerState, key: String): Modifier = onGloballyPositioned { coordinates: LayoutCoordinates ->
    val bounds = coordinates.boundsInRoot()
    state.busy[key] = RectF(bounds.left, bounds.top, bounds.right, bounds.bottom)
}

internal class FullscreenPlayerWatch(
    private val activity: Activity,
    private val frame: FrameLayout,
    private val video: View,
    private val playback: FullscreenPlayback?,
    private val gestures: FullscreenGestures?,
    private val float: (() -> Boolean)?,
    private val used: () -> Unit = {},
) {
    private var player: FullscreenPlayer? = null
    private var floated = false
    private var looks = 0
    private val look = object : Runnable {
        override fun run() {
            val clock = playback?.clock()
            if (player == null && playback != null && clock?.inPlayer == true) {
                player = FullscreenPlayer(activity, frame, video, playback, gestures, float, used).also { frame.addView(it.view, frame.indexOfChild(video) + 1) }
            }
            if (!floated && clock?.popOut == true && float != null) floated = float.invoke()
            looks += 1
            val waiting = player == null || (clock?.popOut == true && !floated)
            if (waiting && looks < MOST_LOOKS) frame.postDelayed(this, LOOK_MS)
        }
    }

    init {
        frame.post(look)
    }

    fun release() {
        frame.removeCallbacks(look)
        player?.release()
        player = null
    }

    private companion object {
        const val LOOK_MS = 200L
        const val MOST_LOOKS = 25
    }
}
