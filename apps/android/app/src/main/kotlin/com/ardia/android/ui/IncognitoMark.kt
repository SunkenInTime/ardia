package com.ardia.android.ui

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathFillType
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.ardia.android.browse.Browser
import com.ardia.design.EyePose
import com.ardia.design.IncognitoEyes
import com.ardia.design.LocalReduceMotion
import com.ardia.mobile.SettingKey
import com.ardia.mobile.SettingValue

private const val GRID = 16f
private const val BROW_STROKE = 1.5f
private val smallestBrow = 44.dp

internal val LocalIncognitoRockMode = compositionLocalOf { false }

@Composable
internal fun ProvideRockMode(browser: Browser, content: @Composable () -> Unit) {
    val values by browser.store.settingValues.collectAsState()
    val rocks = (values[SettingKey.INCOGNITO_ROCK_MODE] as? SettingValue.Bool)?.v1 ?: false
    CompositionLocalProvider(LocalIncognitoRockMode provides rocks, content = content)
}

@Composable
internal fun IncognitoMark(side: Dp, ink: Color, glances: Boolean = false) {
    val reduceMotion = LocalReduceMotion.current
    val rest = IncognitoEyes.rest(rocks = LocalIncognitoRockMode.current && side >= smallestBrow)
    val time = remember(rest) { Animatable(if (glances && !reduceMotion) 0f else rest) }
    LaunchedEffect(time, reduceMotion) {
        if (reduceMotion) time.snapTo(rest)
        else if (time.value < rest) time.animateTo(rest, tween(((rest - time.value) * 1000).toInt(), easing = LinearEasing))
    }
    Canvas(Modifier.size(side)) {
        val pose = IncognitoEyes.pose(time.value)
        val unit = size.minDimension / GRID
        scale(unit, unit, pivot = Offset.Zero) {
            drawPath(eyes(pose), ink)
            if (pose.brow > 0f) {
                drawPath(brows(pose.brow), ink, style = Stroke(BROW_STROKE * (2f * pose.brow).coerceAtMost(1f), cap = StrokeCap.Round))
            }
        }
    }
}

private fun eyes(pose: EyePose) = Path().apply {
    fillType = PathFillType.EvenOdd
    eye(pose, left = 1.05f, lid = 3.25f, drop = 2.5f)
    eye(pose, left = 8.55f, lid = 1.25f, drop = 1.3f)
}

private fun Path.eye(pose: EyePose, left: Float, lid: Float, drop: Float) {
    val right = left + 6.4f
    val top = 3.85f + lid * pose.squint
    val waist = 9f + 1.1f * pose.squint
    moveTo(left, top + 1.1f)
    cubicTo(left, top + 0.45f, left + 0.45f, top, left + 1.1f, top)
    lineTo(right - 1.1f, top)
    cubicTo(right - 0.45f, top, right, top + 0.45f, right, top + 1.1f)
    lineTo(right, waist)
    arcTo(Rect(left, waist - 3.2f, right, waist + 3.2f), 0f, 180f, false)
    close()
    val x = left + 3.2f + 0.9f * pose.gazeX
    val y = 6.7f + 0.8f * pose.gazeY + drop * pose.squint
    addOval(Rect(x - 1.35f, y - 1.5f, x + 1.35f, y + 1.5f))
}

private fun brows(raised: Float) = Path().apply {
    moveTo(1.6f, 6.4f - 1.7f * raised)
    lineTo(7f, 6.6f - 1.05f * raised)
    moveTo(8.9f, 4.6f - 1.3f * raised)
    quadraticTo(11f, 3.6f - 3.3f * raised, 14.7f, 4.4f - 2.3f * raised)
}
