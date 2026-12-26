package com.ardia.android.ui

import android.app.Application
import android.os.Looper
import android.view.ViewGroup
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshots.Snapshot
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.platform.WindowInfo
import androidx.compose.ui.unit.IntSize
import androidx.core.graphics.Insets
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import java.time.Duration
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.launch
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = Application::class)
class KeyboardRoomTest {
    @get:Rule
    val frames = ComposeFrames()

    private object LocalWindow {
        var size: IntSize? = null
        var resize: ((IntSize) -> Unit)? = null
    }

    private object Host : SearchPullHost {
        override val density = 1f
        override val height = 874f
        override val keyboardRoom = 0
        override fun hideKeyboard() = Unit
        override fun showKeyboard() = Unit
        override fun dismiss() = Unit
        override suspend fun glide(from: Float, to: Float, move: (Float) -> Unit) = move(to)
        override suspend fun keyboardBack(room: Int) = awaitCancellation()
        override suspend fun keyboardOpens(room: Int) = awaitCancellation()
    }

    private val controller = Robolectric.buildActivity(ComponentActivity::class.java).setup()
    private val rooms = KeyboardRoom()
    private var serial by mutableLongStateOf(0)
    private var pull = SearchPull(CoroutineScope(Dispatchers.Unconfined), Host)

    init {
        controller.get().setContent {
            val real = LocalWindowInfo.current
            var changed by remember { mutableStateOf<IntSize?>(null) }
            LocalWindow.size = real.containerSize
            LocalWindow.resize = { changed = it }
            val window = remember(real) {
                object : WindowInfo by real {
                    override val containerSize get() = changed ?: real.containerSize
                }
            }
            CompositionLocalProvider(LocalWindowInfo provides window) {
                if (serial > 0) OpensWithItsKeyboard(serial, pull, reduceMotion = false, rooms)
            }
        }
        settle(20)
    }

    @After
    fun closeTheActivity() {
        controller.pause().stop().destroy()
        shadowOf(Looper.getMainLooper()).idle()
    }

    private fun settle(millis: Long) = shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(millis))

    private fun keyboard(height: Int) {
        val insets = WindowInsetsCompat.Builder().setInsets(WindowInsetsCompat.Type.ime(), Insets.of(0, 0, 0, height)).setVisible(WindowInsetsCompat.Type.ime(), height > 0).build()
        ViewCompat.dispatchApplyWindowInsets(controller.get().findViewById<ViewGroup>(android.R.id.content).getChildAt(0), insets)
        settle(20)
    }

    private fun open(keyboardAfter: Long?, height: Int = 900): Int {
        pull = SearchPull(CoroutineScope(Dispatchers.Unconfined), Host)
        Snapshot.withMutableSnapshot { serial += 1 }
        settle(20)
        val rose = pull.heldRoom
        settle(keyboardAfter ?: 2_000)
        if (keyboardAfter != null) keyboard(height)
        settle(1_000)
        keyboard(0)
        settle(100)
        return rose
    }

    @Test
    fun everyOpeningAfterTheFirstRisesHoweverSlowTheKeyboardIs() {
        assertEquals(0, open(keyboardAfter = 300))
        for (wait in listOf(300L, 650L, 900L, 300L, 1_500L)) {
            open(keyboardAfter = wait)
            assertEquals("after a keyboard that took $wait ms", 900, open(keyboardAfter = 300))
        }
    }

    @Test
    fun aWindowThatChangesWhileWaitingForgetsTheHeightItOpenedWith() {
        open(keyboardAfter = 300)
        val tall = LocalWindow.size!!
        pull = SearchPull(CoroutineScope(Dispatchers.Unconfined), Host)
        Snapshot.withMutableSnapshot { serial += 1 }
        settle(20)
        LocalWindow.resize?.invoke(IntSize(tall.height, tall.width))
        rooms.settled(IntSize(tall.height, tall.width), 500)
        settle(2_000)
        assertEquals("the size it opened with", 0, rooms.expected(tall))
        assertEquals("the other size keeps its own", 500, rooms.expected(IntSize(tall.height, tall.width)))
    }

    private var now by mutableIntStateOf(0)
    private var end by mutableIntStateOf(0)

    private fun insets(at: Int, to: Int) {
        Snapshot.withMutableSnapshot {
            now = at
            end = to
        }
        settle(20)
    }

    private fun waiting(): Job = CoroutineScope(Dispatchers.Main).launch { untilKeyboardStands(900, { now }, { end }) }.also { settle(20) }

    @Test
    fun aKeyboardThatIsStillRisingIsWaitedFor() {
        val wait = waiting()
        settle(600)
        insets(0, 700)
        settle(300)
        insets(400, 700)
        assertTrue("still rising after ${SearchDismiss.KEYBOARD_RETURN_MILLIS} ms", wait.isActive)
        insets(700, 700)
        assertFalse("standing lower than last time", wait.isActive)
    }

    @Test
    fun aKeyboardThatNeverComesIsGivenUpOn() {
        val wait = waiting()
        settle(600)
        assertTrue(wait.isActive)
        settle(200)
        assertFalse(wait.isActive)
    }

    @Test
    fun aNewHeightIsUsedNextTimeAndNoKeyboardMeansNoRise() {
        open(keyboardAfter = 300)
        assertEquals(900, open(keyboardAfter = 300, height = 700))
        assertEquals(700, open(keyboardAfter = null))
        assertEquals(0, open(keyboardAfter = null))
    }
}
