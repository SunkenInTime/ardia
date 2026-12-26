package com.ardia.android.ui

import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.platform.InterceptPlatformTextInput
import androidx.compose.ui.platform.PlatformTextInputInterceptor
import androidx.compose.ui.platform.PlatformTextInputMethodRequest

internal fun incognitoImeOptions(imeOptions: Int, incognito: Boolean): Int =
    if (incognito) imeOptions or EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING else imeOptions

@OptIn(ExperimentalComposeUiApi::class)
@Composable
internal fun NoPersonalizedLearning(enabled: Boolean, content: @Composable () -> Unit) {
    val interceptor = remember(enabled) {
        PlatformTextInputInterceptor { request, next ->
            next.startInputMethod(
                object : PlatformTextInputMethodRequest {
                    override fun createInputConnection(outAttributes: EditorInfo): InputConnection {
                        val connection = request.createInputConnection(outAttributes)
                        outAttributes.imeOptions = incognitoImeOptions(outAttributes.imeOptions, enabled)
                        return connection
                    }
                },
            )
        }
    }
    InterceptPlatformTextInput(interceptor, content)
}
