package com.ardia.android.ui

import android.view.KeyEvent
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputConnectionWrapper
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imeAnimationSource
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.platform.InterceptPlatformTextInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.PlatformTextInputInterceptor
import androidx.compose.ui.platform.PlatformTextInputMethodRequest
import androidx.compose.ui.platform.PlatformTextInputSession
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

@OptIn(ExperimentalComposeUiApi::class, ExperimentalLayoutApi::class)
@Composable
internal fun KeyboardKeepsItsField(content: @Composable () -> Unit) {
    val scope = rememberCoroutineScope()
    val density = LocalDensity.current
    val ime = WindowInsets.ime
    val imeAtStart = WindowInsets.imeAnimationSource
    val height = rememberUpdatedState { maxOf(ime.getBottom(density), imeAtStart.getBottom(density)) }
    val keyboard = rememberUpdatedState(LocalSoftwareKeyboardController.current)
    val sessions = remember(scope) {
        HeldKeyboard(scope) {
            withFrameNanos {}
            keyboard.value?.hide()
            withContext(Dispatchers.Main) {
                withTimeoutOrNull(KEYBOARD_LEAVES_WITHIN_MILLIS) { snapshotFlow { height.value() }.first { it == 0 } }
            }
        }
    }
    InterceptPlatformTextInput(sessions, content)
}

@OptIn(ExperimentalComposeUiApi::class)
private class HeldKeyboard(private val scope: CoroutineScope, private val leave: suspend () -> Unit) : PlatformTextInputInterceptor {
    private var leaving: Job? = null

    override suspend fun interceptStartInputMethod(request: PlatformTextInputMethodRequest, nextHandler: PlatformTextInputSession): Nothing {
        leaving?.cancelAndJoin()
        val field = DetachableField(request, nextHandler.view)
        val session = scope.launch(start = CoroutineStart.UNDISPATCHED) { nextHandler.startInputMethod(field) }
        try {
            awaitCancellation()
        } finally {
            field.detach()
            leaving = scope.launch(start = CoroutineStart.UNDISPATCHED) {
                try {
                    leave()
                } finally {
                    session.cancel()
                }
            }
        }
    }
}

private class DetachableField(private val request: PlatformTextInputMethodRequest, private val view: View) : PlatformTextInputMethodRequest {
    private val connections = mutableListOf<InputConnectionWrapper>()
    private var detached = false

    override fun createInputConnection(outAttributes: EditorInfo): InputConnection {
        val target = if (detached) nothing() else request.createInputConnection(outAttributes)
        return InputConnectionWrapper(target, true).also { connections += it }
    }

    fun detach() {
        detached = true
        connections.forEach { it.setTarget(nothing()) }
        connections.clear()
    }

    private fun nothing(): InputConnection = object : BaseInputConnection(view, true) {
        override fun sendKeyEvent(event: KeyEvent): Boolean = true
    }
}
