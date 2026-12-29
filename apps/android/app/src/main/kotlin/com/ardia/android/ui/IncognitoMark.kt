package com.ardia.android.ui

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathFillType
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.unit.Dp
import com.ardia.design.EyeGaze
import com.ardia.design.IncognitoEyes
import com.ardia.design.LocalReduceMotion

private const val GRID = 16f

@Composable
internal fun IncognitoMark(side: Dp, ink: Color, glances: Boolean = false) {
    val reduceMotion = LocalReduceMotion.current
    val progress = remember { Animatable(if (glances && !reduceMotion) 0f else 1f) }
    LaunchedEffect(reduceMotion) {
        if (reduceMotion) progress.snapTo(1f)
        else if (progress.value < 1f) progress.animateTo(1f, tween(((1f - progress.value) * IncognitoEyes.MILLIS).toInt(), easing = LinearEasing))
    }
    Canvas(Modifier.size(side)) {
        val unit = size.minDimension / GRID
        scale(unit, unit, pivot = Offset.Zero) { drawPath(eyes(IncognitoEyes.gaze(progress.value)), ink) }
    }
}

private fun eyes(gaze: EyeGaze) = Path().apply {
    fillType = PathFillType.EvenOdd
    eye(gaze, left = 1.05f)
    eye(gaze, left = 8.55f)
}

private fun Path.eye(gaze: EyeGaze, left: Float) {
    val right = left + 6.4f
    moveTo(left, 4.95f)
    cubicTo(left, 4.3f, left + 0.45f, 3.85f, left + 1.1f, 3.85f)
    lineTo(right - 1.1f, 3.85f)
    cubicTo(right - 0.45f, 3.85f, right, 4.3f, right, 4.95f)
    lineTo(right, 9f)
    arcTo(Rect(left, 5.8f, right, 12.2f), 0f, 180f, false)
    close()
    val x = left + 3.2f + 0.9f * gaze.x
    val y = 6.7f + 0.8f * gaze.y
    addOval(Rect(x - 1.35f, y - 1.5f, x + 1.35f, y + 1.5f))
}
