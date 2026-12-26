package com.ardia.android.ui

import android.app.Application
import android.os.Looper
import android.os.SystemClock
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.core.graphics.Insets
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import java.io.File
import java.time.Duration
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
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

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = Application::class, qualifiers = "w400dp-h800dp-xhdpi")
class LeavesWithItsKeyboardTest {
    @get:Rule
    val frames = ComposeFrames()

    private enum class Step { SearchOpens, SearchCloses, KeyboardOpens, KeyboardLeaves }

    private val controller = Robolectric.buildActivity(ComponentActivity::class.java).setup()
    private var search by mutableStateOf<String?>(null)
    private var pageTaps = 0
    private var fieldTaps = 0
    private val fieldKeys = mutableListOf<Int>()
    private val content: View

    init {
        controller.get().setContent {
            Box(Modifier.fillMaxSize().clickable { pageTaps += 1 })
            LeavesWithItsKeyboard(search) { text, _ ->
                val focus = remember { FocusRequester() }
                Box(Modifier.fillMaxSize().clickable { fieldTaps += 1 }) {
                    BasicTextField(
                        text,
                        {},
                        Modifier.focusRequester(focus).onPreviewKeyEvent {
                            fieldKeys += it.nativeKeyEvent.keyCode
                            true
                        },
                    )
                }
                LaunchedEffect(text) { focus.requestFocus() }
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

    private fun settle(millis: Long = 50) = shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(millis))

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
            Step.SearchOpens -> search = "ardia"
            Step.SearchCloses -> search = null
            Step.KeyboardOpens -> keyboard(HEIGHT)
            Step.KeyboardLeaves -> keyboard(0)
        }
        settle()
    }

    private fun keyboardHasAField(): Boolean = (content as ViewGroup).getChildAt(0).onCheckIsTextEditor()

    private fun tap() {
        val at = SystemClock.uptimeMillis()
        for ((action, time) in listOf(MotionEvent.ACTION_DOWN to at, MotionEvent.ACTION_UP to at + 20)) {
            val event = MotionEvent.obtain(at, time, action, 400f, 900f, 0)
            content.dispatchTouchEvent(event)
            event.recycle()
        }
        settle()
    }

    @Test
    fun theKeyboardNeverLosesItsFieldWhileItIsOnScreenInAnyOrder() {
        val orders = (1..ORDER_LENGTH).fold(listOf(emptyList<Step>())) { all, _ -> all.flatMap { order -> Step.entries.map { order + it } } }
        for (order in orders) {
            take(Step.SearchCloses)
            take(Step.KeyboardLeaves)
            var up = false
            var held = false
            for (step in order) {
                take(step)
                when (step) {
                    Step.SearchOpens -> held = true
                    Step.SearchCloses -> held = held && up
                    Step.KeyboardOpens -> up = true
                    Step.KeyboardLeaves -> {
                        up = false
                        held = search != null
                    }
                }
                assertEquals("$order at $step", held, keyboardHasAField())
            }
        }
    }

    @Test
    fun aSearchThatIsLeavingTakesNoTouches() {
        take(Step.SearchOpens)
        take(Step.KeyboardOpens)
        tap()
        assertEquals(1 to 0, fieldTaps to pageTaps)
        take(Step.SearchCloses)
        tap()
        assertTrue(keyboardHasAField())
        assertEquals(1 to 1, fieldTaps to pageTaps)
    }

    private fun press(key: Int): Boolean = content.dispatchKeyEvent(KeyEvent(0, 0, KeyEvent.ACTION_DOWN, key, 0, KeyEvent.META_CTRL_ON)).also { settle() }

    @Test
    fun aSearchThatIsLeavingTakesNoKeysButLeavesTheSystemsAlone() {
        take(Step.SearchOpens)
        take(Step.KeyboardOpens)
        press(KeyEvent.KEYCODE_C)
        assertEquals(listOf(KeyEvent.KEYCODE_C), fieldKeys)
        take(Step.SearchCloses)
        assertTrue(keyboardHasAField())
        assertTrue(press(KeyEvent.KEYCODE_C))
        assertEquals("a copy shortcut never reaches the hidden field", listOf(KeyEvent.KEYCODE_C), fieldKeys)
        press(KeyEvent.KEYCODE_VOLUME_UP)
        press(KeyEvent.KEYCODE_BACK)
        assertEquals("Back and volume pass", listOf(KeyEvent.KEYCODE_C, KeyEvent.KEYCODE_VOLUME_UP, KeyEvent.KEYCODE_BACK), fieldKeys)
    }

    @Test
    fun aKeyboardThatStaysForThePageDoesNotHoldSearch() {
        take(Step.SearchOpens)
        take(Step.KeyboardOpens)
        take(Step.SearchCloses)
        assertTrue(keyboardHasAField())
        settle(KEYBOARD_LEAVES_WITHIN_MILLIS / 2)
        assertTrue(keyboardHasAField())
        settle(KEYBOARD_LEAVES_WITHIN_MILLIS / 2)
        settle()
        assertEquals(false, keyboardHasAField())
    }

    @Test
    fun searchIsOnlyShownThroughIt() {
        val shown = File("src/main/kotlin/com/ardia/android").walkTopDown().filter { it.extension == "kt" }
            .flatMap { it.readLines() }.filter { "SearchSheet(" in it && "fun SearchSheet(" !in it }.toList()
        assertEquals(1, shown.size)
        assertTrue("Show SearchSheet inside LeavesWithItsKeyboard.", "LeavesWithItsKeyboard(search?.let { OpenSearch(it, incognito) }) {" in shown.single())
    }

    @Test
    fun aPullThatIsStillHeldWhenSearchLeavesCannotBringItsKeyboardBack() {
        val sheet = File("src/main/kotlin/com/ardia/android/ui/SearchSheet.kt").readText()
        assertTrue("LaunchedEffect(session.serial, leaving) { if (leaving) pull.close() }" in sheet)
        val asked = mutableListOf<String>()
        val pull = SearchPull(
            CoroutineScope(Dispatchers.Unconfined),
            object : SearchPullHost {
                override val density = 1f
                override val height = 800f
                override val keyboardRoom = 300

                override fun hideKeyboard() {
                    asked += "hide"
                }

                override fun showKeyboard() {
                    asked += "show"
                }

                override fun dismiss() {
                    asked += "dismiss"
                }

                override suspend fun glide(from: Float, to: Float, move: (Float) -> Unit) = move(to)

                override suspend fun keyboardBack(room: Int) = Unit
                override suspend fun keyboardOpens(room: Int) = Unit
            },
        )
        pull.drag(20f)
        pull.close()
        pull.drag(200f)
        pull.release(900f)
        assertEquals(listOf("hide"), asked)
    }

    private companion object {
        const val HEIGHT = 900
        const val ORDER_LENGTH = 4
    }
}
