package com.ardia.android.ui

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.dropShadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.shadow.Shadow
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.input.pointer.util.addPointerInputChange
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.DpOffset
import androidx.compose.ui.unit.dp
import com.ardia.android.R
import com.ardia.design.ArdiaSpring
import com.ardia.design.SwiftEasing
import kotlinx.coroutines.launch
import kotlin.math.tanh
import com.ardia.design.Corners

private val settleSpring = ArdiaSpring(response = 0.55f, dampingFraction = 0.5f)
private val liftSpring = ArdiaSpring(response = 0.18f, dampingFraction = 1f)
private val pressSpring = ArdiaSpring(response = 0.1f, dampingFraction = 1f)

@Composable
internal fun Modifier.startPress(pressed: Boolean, pressedAlpha: Float = StartLayout.GLYPH_PRESSED_ALPHA): Modifier {
    val spring = if (pressed) pressSpring else liftSpring
    val opacity by animateFloatAsState(if (pressed) pressedAlpha else 1f, spring.spec(), label = "startPress")
    return graphicsLayer { alpha = opacity }
}

@Composable
fun StartMark(incognito: Boolean, ink: Color, reduceMotion: Boolean, enabled: Boolean, onOpen: () -> Unit, modifier: Modifier = Modifier) {
    val reach = with(LocalDensity.current) { StartLayout.dragReach.toPx() }
    val haptics = LocalHapticFeedback.current
    val scope = rememberCoroutineScope()
    val x = remember { Animatable(0f) }
    val y = remember { Animatable(0f) }
    val lifted = remember { Animatable(0f) }
    val presses = remember { MutableInteractionSource() }
    val pressed by presses.collectIsPressedAsState()
    fun release(velocityX: Float, velocityY: Float) {
        if (reduceMotion) {
            scope.launch { x.animateTo(0f, tween(StartLayout.REDUCED_MS, easing = SwiftEasing.easeOut)) }
            scope.launch { y.animateTo(0f, tween(StartLayout.REDUCED_MS, easing = SwiftEasing.easeOut)) }
            scope.launch { lifted.snapTo(0f) }
        } else {
            scope.launch { x.animateTo(0f, settleSpring.spec(), initialVelocity = velocityX * StartLayout.DRAG_FOLLOW) }
            scope.launch { y.animateTo(0f, settleSpring.spec(), initialVelocity = velocityY * StartLayout.DRAG_FOLLOW) }
            scope.launch { lifted.animateTo(0f, settleSpring.spec()) }
        }
    }
    Box(
        modifier
            .pointerInput(reduceMotion, enabled, reach) {
                if (!enabled) return@pointerInput
                val tracker = VelocityTracker()
                var travel = Offset.Zero
                detectDragGestures(
                    onDragStart = {
                        tracker.resetTracking()
                        travel = Offset.Zero
                        if (!reduceMotion) scope.launch { lifted.animateTo(1f, liftSpring.spec()) }
                    },
                    onDragEnd = {
                        val velocity = tracker.calculateVelocity()
                        release(velocity.x, velocity.y)
                    },
                    onDragCancel = { release(0f, 0f) },
                ) { change, amount ->
                    change.consume()
                    tracker.addPointerInputChange(change)
                    travel += amount
                    val followX = reach * tanh(travel.x * StartLayout.DRAG_FOLLOW / reach)
                    val followY = reach * tanh(travel.y * StartLayout.DRAG_FOLLOW / reach)
                    scope.launch { x.snapTo(followX) }
                    scope.launch { y.snapTo(followY) }
                }
            }
            .clickable(interactionSource = presses, indication = null, enabled = enabled, role = Role.Button) {
                haptics.performHapticFeedback(HapticFeedbackType.VirtualKey)
                onOpen()
            }
            .semantics { contentDescription = if (incognito) "New Incognito Tab" else "New Tab" }
            .graphicsLayer {
                translationX = x.value
                translationY = y.value
                rotationZ = if (reduceMotion) 0f else x.value / reach * StartLayout.DRAG_TILT
                val scale = if (reduceMotion) 1f else 1f + (StartLayout.DRAG_LIFT - 1f) * lifted.value
                scaleX = scale
                scaleY = scale
            }
            .startPress(pressed, StartLayout.LOGO_PRESSED_ALPHA),
        contentAlignment = Alignment.Center,
    ) {
        if (incognito) IncognitoMark(StartLayout.logoSide, ink, glances = true) else StartAppIcon(StartLayout.logoSide)
    }
}

@Composable
private fun StartAppIcon(side: Dp) {
    val shape = Corners.of(side * StartLayout.LOGO_CORNER)
    Image(
        painter = painterResource(R.drawable.start_app_icon),
        contentDescription = null,
        contentScale = ContentScale.Crop,
        modifier = Modifier
            .size(side)
            .dropShadow(shape, Shadow(radius = 20.dp, color = Color.Black.copy(alpha = 0.12f), offset = DpOffset(0.dp, 4.dp)))
            .clip(shape)
            .background(StartLayout.logoFill),
    )
}
