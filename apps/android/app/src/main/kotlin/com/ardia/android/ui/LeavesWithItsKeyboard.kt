package com.ardia.android.ui

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imeAnimationSource
import androidx.compose.foundation.layout.offset
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.IntOffset
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

internal const val KEYBOARD_LEAVES_WITHIN_MILLIS = 1_000L
private const val OFF_SCREEN = 100_000

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun <T : Any> LeavesWithItsKeyboard(shown: T?, content: @Composable (T, leaving: Boolean) -> Unit) {
    val density = LocalDensity.current
    val ime = WindowInsets.ime
    val imeAtStart = WindowInsets.imeAnimationSource
    val keyboard = LocalSoftwareKeyboardController.current
    var last by remember { mutableStateOf(shown) }
    if (shown != null) last = shown
    val leaving = shown == null
    LaunchedEffect(leaving) {
        if (!leaving || last == null) return@LaunchedEffect
        keyboard?.hide()
        withContext(Dispatchers.Main) {
            withTimeoutOrNull(KEYBOARD_LEAVES_WITHIN_MILLIS) {
                snapshotFlow { maxOf(ime.getBottom(density), imeAtStart.getBottom(density)) }.first { it == 0 }
            }
        }
        last = null
    }
    val held = last ?: return
    Box(
        Modifier
            .fillMaxSize()
            .offset { IntOffset(0, if (leaving) OFF_SCREEN else 0) }
            .onPreviewKeyEvent { leaving && !it.nativeKeyEvent.isSystem }
            .then(if (leaving) Modifier.clearAndSetSemantics {} else Modifier),
    ) { content(held, leaving) }
}
