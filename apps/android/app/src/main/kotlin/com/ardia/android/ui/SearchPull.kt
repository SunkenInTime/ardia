package com.ardia.android.ui

import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.offset
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.Velocity
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

internal object SearchDismiss {
    const val KEYBOARD_RELEASE = 8f
    const val KEYBOARD_RETURN_MILLIS = 700L
    private const val FLING_VELOCITY = 800f
    private const val KEEP_VELOCITY = -250f
    private const val PROJECTION = 0.12f
    private const val FAR_ENOUGH = 120f
    private const val HEIGHT_SHARE = 0.35f
    private const val SCRIM_CLEARS_AT = 400f

    fun shouldDismiss(pull: Float, velocity: Float, height: Float): Boolean = when {
        velocity >= FLING_VELOCITY -> true
        velocity <= KEEP_VELOCITY -> false
        else -> pull + PROJECTION * velocity >= min(height * HEIGHT_SHARE, FAR_ENOUGH)
    }

    fun scrimShare(pull: Float): Float = (1f - pull / SCRIM_CLEARS_AT).coerceIn(0f, 1f)
}

internal interface SearchPullHost {
    val density: Float
    val height: Float
    val keyboardRoom: Int

    fun hideKeyboard()
    fun showKeyboard()
    fun dismiss()
    suspend fun glide(from: Float, to: Float, move: (Float) -> Unit)
    suspend fun keyboardBack(room: Int)
    suspend fun keyboardOpens(room: Int)
}

internal class SearchPull(private val scope: CoroutineScope, private val host: SearchPullHost) : NestedScrollConnection {
    var offset by mutableFloatStateOf(0f)
        private set
    var heldRoom by mutableIntStateOf(0)
        private set
    private var returning: Job? = null
    private var returnsKeyboard = false
    private var closed = false

    val pull: Float get() = offset / host.density

    fun drag(delta: Float): Float {
        if (closed) return 0f
        returning?.cancel()
        val before = offset
        offset = max(before + delta, 0f)
        if (pull > SearchDismiss.KEYBOARD_RELEASE && !returnsKeyboard) letKeyboardGo()
        return offset - before
    }

    fun release(velocity: Float) {
        if (closed || (offset == 0f && heldRoom == 0)) return
        if (offset > 0f && SearchDismiss.shouldDismiss(pull, velocity / host.density, host.height / host.density)) {
            host.dismiss()
            return
        }
        returning?.cancel()
        returning = scope.launch {
            if (returnsKeyboard) {
                returnsKeyboard = false
                host.showKeyboard()
            }
            host.glide(offset, 0f) { offset = it }
            handOverToKeyboard(host::keyboardBack)
        }
    }

    fun open(room: Int) {
        if (closed || room == 0) return
        returning?.cancel()
        returning = scope.launch {
            host.glide(host.keyboardRoom.toFloat(), room.toFloat()) { heldRoom = it.roundToInt() }
            handOverToKeyboard(host::keyboardOpens)
        }
    }

    private suspend fun handOverToKeyboard(waitFor: suspend (Int) -> Unit) {
        if (heldRoom == 0) return
        waitFor(heldRoom)
        val room = min(host.keyboardRoom, heldRoom)
        if (room < heldRoom) host.glide(heldRoom.toFloat(), room.toFloat()) { heldRoom = it.roundToInt() }
        heldRoom = 0
    }

    fun close() {
        closed = true
        returning?.cancel()
    }

    private fun letKeyboardGo() {
        heldRoom = max(heldRoom, host.keyboardRoom)
        if (heldRoom == 0) return
        returnsKeyboard = true
        host.hideKeyboard()
    }

    override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset =
        if (source == NestedScrollSource.UserInput && offset > 0f && available.y < 0f) Offset(0f, drag(available.y)) else Offset.Zero

    override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset =
        if (source == NestedScrollSource.UserInput && available.y > 0f) Offset(0f, drag(available.y)) else Offset.Zero

    override suspend fun onPreFling(available: Velocity): Velocity {
        if (offset == 0f) {
            release(0f)
            return Velocity.Zero
        }
        release(available.y)
        return available
    }
}

@Composable
internal fun Modifier.pullsDown(pull: SearchPull): Modifier = this
    .nestedScroll(pull)
    .draggable(rememberDraggableState { pull.drag(it) }, Orientation.Vertical, onDragStopped = { pull.release(it) })
    .offset { IntOffset(0, pull.offset.roundToInt()) }
