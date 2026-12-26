package com.ardia.android.ui

import android.app.Application
import android.os.Looper
import android.view.KeyEvent
import android.view.View
import android.view.ViewGroup
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusManager
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.InterceptPlatformTextInput
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.PlatformTextInputInterceptor
import androidx.compose.ui.platform.PlatformTextInputMethodRequest
import androidx.compose.ui.platform.SoftwareKeyboardController
import androidx.compose.ui.unit.dp
import androidx.core.graphics.Insets
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import java.io.File
import java.time.Duration
import kotlinx.coroutines.awaitCancellation
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

@OptIn(ExperimentalComposeUiApi::class)
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = Application::class, qualifiers = "w400dp-h800dp-xhdpi")
class KeyboardKeepsItsFieldTest {
    @get:Rule
    val frames = ComposeFrames()

    private enum class Step { Opens, ScreenGoes, FocusGoes, KeyboardOpens, KeyboardLeaves }

    private val controller = Robolectric.buildActivity(ComponentActivity::class.java).setup()
    private var shown by mutableStateOf<String?>(null)
    private val typed = mutableListOf<String>()
    private val fields = mutableListOf<PlatformTextInputMethodRequest>()
    private var hides = 0
    private lateinit var focus: FocusManager
    private val asked = object : SoftwareKeyboardController {
        override fun show() = Unit

        override fun hide() {
            hides += 1
        }
    }
    private val system = PlatformTextInputInterceptor { request, _ ->
        fields += request
        try {
            awaitCancellation()
        } finally {
            fields -= request
        }
    }
    private val content: View

    init {
        controller.get().setContent {
            CompositionLocalProvider(LocalSoftwareKeyboardController provides asked) {
                InterceptPlatformTextInput(system) {
                    KeyboardKeepsItsField {
                        focus = LocalFocusManager.current
                        Column(Modifier.fillMaxSize()) {
                            Box(Modifier.size(1.dp).focusable())
                            shown?.let { name ->
                                val field = remember(name) { FocusRequester() }
                                var text by remember(name) { mutableStateOf("") }
                                key(name) { BasicTextField(text, { text = it; typed += "$name:$it" }, Modifier.focusRequester(field)) }
                                LaunchedEffect(name) { field.requestFocus() }
                            }
                        }
                    }
                }
            }
        }
        settle()
        content = controller.get().findViewById<ViewGroup>(android.R.id.content).getChildAt(0)
    }

    @After
    fun closeTheActivity() {
        controller.pause().stop().destroy()
        shadowOf(Looper.getMainLooper()).idle()
    }

    private fun settle(millis: Long = 60) = shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(millis))

    private fun keyboard(height: Int) {
        val insets = WindowInsetsCompat.Builder()
            .setInsets(WindowInsetsCompat.Type.ime(), Insets.of(0, 0, 0, height))
            .setVisible(WindowInsetsCompat.Type.ime(), height > 0)
            .build()
        ViewCompat.dispatchApplyWindowInsets(content, insets)
        settle()
    }

    private fun take(step: Step) {
        when (step) {
            Step.Opens -> shown = "search"
            Step.ScreenGoes -> shown = null
            Step.FocusGoes -> focus.clearFocus()
            Step.KeyboardOpens -> keyboard(900)
            Step.KeyboardLeaves -> keyboard(0)
        }
        settle()
    }

    private fun connect(info: EditorInfo = EditorInfo()): InputConnection = fields.single().createInputConnection(info)

    @Test
    fun theKeyboardKeepsItsFieldUntilItHasGoneInAnyOrder() {
        val orders = (1..4).fold(listOf(emptyList<Step>())) { all, _ -> all.flatMap { order -> Step.entries.map { order + it } } }
        for (order in orders) {
            take(Step.ScreenGoes)
            take(Step.KeyboardLeaves)
            var up = false
            var used = false
            var held = false
            for (step in order) {
                if (step == Step.Opens && shown == null) used = true
                if (step == Step.ScreenGoes || step == Step.FocusGoes) used = false
                take(step)
                if (step == Step.KeyboardOpens) up = true
                if (step == Step.KeyboardLeaves) up = false
                held = used || (held && up)
                assertEquals("$order at $step", if (held) 1 else 0, fields.size)
            }
        }
    }

    @Test
    fun whateverTheKeyboardSendsAfterwardsGoesNowhere() {
        for (goes in listOf(Step.ScreenGoes, Step.FocusGoes)) {
            take(Step.Opens)
            take(Step.KeyboardOpens)
            val open = connect()
            open.commitText("private words", 1)
            settle()
            assertEquals(listOf("search:private words"), typed)
            assertEquals("private words", open.getTextBeforeCursor(100, 0).toString())
            take(goes)
            for (connection in listOf(open, connect())) {
                connection.commitText("more", 1)
                connection.performEditorAction(EditorInfo.IME_ACTION_GO)
                connection.sendKeyEvent(KeyEvent(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_A))
                settle()
                assertTrue("the words can't be read back", "private" !in connection.getTextBeforeCursor(100, 0).toString())
            }
            assertEquals(listOf("search:private words"), typed)
            typed.clear()
            take(Step.ScreenGoes)
            take(Step.KeyboardLeaves)
        }
    }

    @Test
    fun theNextFieldTakesTheKeyboardAtOnceAndItIsNeverHidden() {
        take(Step.Opens)
        take(Step.KeyboardOpens)
        shown = "find"
        settle()
        assertEquals(1, fields.size)
        assertEquals(0, hides)
        connect().commitText("line", 1)
        settle()
        assertEquals(listOf("find:line"), typed)
        settle(KEYBOARD_LEAVES_WITHIN_MILLIS * 2)
        assertEquals("the first field's wait doesn't end the next one", 1, fields.size)
    }

    @Test
    fun openingAgainWhileTheKeyboardLeavesTakesItBack() {
        take(Step.Opens)
        take(Step.KeyboardOpens)
        take(Step.ScreenGoes)
        assertEquals(1, hides)
        take(Step.Opens)
        connect().commitText("again", 1)
        settle(KEYBOARD_LEAVES_WITHIN_MILLIS * 2)
        assertEquals(listOf("search:again"), typed)
        assertEquals(1, fields.size)
    }

    @Test
    fun aKeyboardThatStaysForThePageIsLetGoAfterASecond() {
        take(Step.Opens)
        take(Step.KeyboardOpens)
        take(Step.ScreenGoes)
        settle(KEYBOARD_LEAVES_WITHIN_MILLIS / 2)
        assertEquals(1, fields.size)
        settle(KEYBOARD_LEAVES_WITHIN_MILLIS)
        assertEquals(0, fields.size)
    }

    @Test
    fun theWholeAppIsInsideIt() {
        val activity = File("src/main/kotlin/com/ardia/android/MainActivity.kt").readText()
        assertTrue("setContent {\n            KeyboardKeepsItsField {" in activity)
    }
}
