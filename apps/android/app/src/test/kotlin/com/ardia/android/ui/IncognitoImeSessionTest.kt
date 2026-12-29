package com.ardia.android.ui

import android.app.Application
import android.os.Looper
import android.view.inputmethod.EditorInfo
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.platform.InterceptPlatformTextInput
import androidx.compose.ui.platform.PlatformTextInputInterceptor
import java.time.Duration
import kotlinx.coroutines.awaitCancellation
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

@OptIn(ExperimentalComposeUiApi::class)
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = Application::class)
class IncognitoImeSessionTest {
    @get:Rule
    val frames = ComposeFrames()

    private val learningOff = mutableListOf<Boolean>()
    private val focus = mutableListOf<Boolean>()
    private var incognito by mutableStateOf(false)
    private var text by mutableStateOf("draft")

    private val keyboard = PlatformTextInputInterceptor { request, _ ->
        val info = EditorInfo()
        request.createInputConnection(info)
        learningOff += info.imeOptions and EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING != 0
        awaitCancellation()
    }

    private fun settle() = shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(50))

    @Test
    fun switchingIncognitoWhileTypingRestartsTheKeyboardAndKeepsTheField() {
        val activity = Robolectric.buildActivity(ComponentActivity::class.java).setup().get()
        activity.setContent {
            val requester = remember { FocusRequester() }
            InterceptPlatformTextInput(keyboard) {
                NoPersonalizedLearning(incognito) {
                    BasicTextField(text, { text = it }, Modifier.focusRequester(requester).onFocusChanged { focus += it.isFocused })
                }
            }
            LaunchedEffect(Unit) { requester.requestFocus() }
        }
        settle()
        assertEquals(listOf(false), learningOff)
        incognito = true
        settle()
        assertEquals(listOf(false, true), learningOff)
        incognito = false
        settle()
        assertEquals(listOf(false, true, false), learningOff)
        assertEquals("draft", text)
        assertEquals(listOf(false, true), focus)
    }
}
