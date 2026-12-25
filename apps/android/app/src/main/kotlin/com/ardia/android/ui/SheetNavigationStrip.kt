package com.ardia.android.ui

import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.findRootCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.platform.LocalDensity

@Composable
internal fun Modifier.solidNavigationStrip(
    color: Color,
    navigation: Int = WindowInsets.navigationBars.getBottom(LocalDensity.current),
): Modifier {
    var top by remember { mutableFloatStateOf(Float.POSITIVE_INFINITY) }
    return onGloballyPositioned { top = it.findRootCoordinates().size.height - it.positionInRoot().y - navigation }
        .drawWithContent {
            drawContent()
            if (top < size.height) drawRect(color, topLeft = Offset(0f, top))
        }
}
