package com.ardia.android.ui

import android.app.Application
import android.graphics.Bitmap
import android.graphics.Canvas
import android.os.Looper
import android.os.SystemClock
import android.view.MotionEvent
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import java.io.File
import java.time.Duration
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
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
import org.robolectric.android.controller.ActivityController
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = Application::class)
class SearchPullTest {
    @get:Rule
    val frames = ComposeFrames()

    private class Host(override var keyboardRoom: Int = ROOM, private val glides: Boolean = false) : SearchPullHost {
        override val density = 1f
        override val height = 874f
        var dismissed = 0
        var wantsKeyboard = true
        var settling: CompletableDeferred<Unit>? = null
        var gliding: CompletableDeferred<Unit>? = null

        override fun hideKeyboard() {
            wantsKeyboard = false
        }

        override fun showKeyboard() {
            wantsKeyboard = true
        }

        override fun dismiss() {
            dismissed += 1
        }

        override suspend fun glide(from: Float, to: Float, move: (Float) -> Unit) {
            if (glides) {
                move((from + to) / 2)
                CompletableDeferred<Unit>().also { gliding = it }.await()
            }
            move(to)
        }

        override suspend fun keyboardBack(room: Int) = CompletableDeferred<Unit>().also { settling = it }.await()

        override suspend fun keyboardOpens(room: Int) = keyboardBack(room)
    }

    private val host = Host()
    private val pull = SearchPull(CoroutineScope(Dispatchers.Unconfined), host)
    private val tops = mutableMapOf<String, Float>()
    private var opened: ActivityController<ComponentActivity>? = null
    private val activity get() = opened!!.get()

    private fun open() {
        opened = Robolectric.buildActivity(ComponentActivity::class.java).setup()
    }

    @After
    fun nothingIsLeftRunningForTheNextTest() {
        if (opened == null) return
        settle()
        opened!!.pause().stop().destroy()
        shadowOf(Looper.getMainLooper()).idle()
    }

    @Test
    fun theThresholdsAreTheIPhones() {
        for ((translation, velocity, dismisses) in listOf(
            Triple(10f, 900f, true),
            Triple(300f, -300f, false),
            Triple(100f, 200f, true),
            Triple(40f, 0f, false),
            Triple(120f, 0f, true),
        )) assertEquals("$translation at $velocity", dismisses, SearchDismiss.shouldDismiss(translation, velocity, 874f))
        val iphone = File("../../iphone/ArdiaUI/Sources/ArdiaSearch/Model/SearchOutcome.swift").readText()
        val android = File("src/main/kotlin/com/ardia/android/ui/SearchPull.kt").readText()
        fun here(name: String) = Regex("""val $name = (-?[\d.]+)f""").find(android)!!.groupValues[1].toFloat()
        for ((swift, kotlin) in mapOf("keyboardRelease" to "KEYBOARD_RELEASE", "flingVelocity" to "FLING_VELOCITY", "keepVelocity" to "KEEP_VELOCITY", "projection" to "PROJECTION")) {
            val there = Regex("""let $swift: CGFloat = (-?[\d.]+)""").find(iphone)!!.groupValues[1].toFloat()
            assertEquals(swift, there, here(kotlin))
        }
        val farEnough = Regex("""return translation \+ projection \* velocity >= min\(height \* ([\d.]+), ([\d.]+)\)""").find(iphone)!!.groupValues.drop(1).map(String::toFloat)
        assertEquals(farEnough, listOf(here("HEIGHT_SHARE"), here("FAR_ENOUGH")))
    }

    private fun show(): Float {
        open()
        activity.setContent {
            Box(Modifier.fillMaxSize()) {
                Column(Modifier.align(Alignment.BottomCenter).pullsDown(pull).fillMaxWidth().onGloballyPositioned { tops["panel"] = it.positionInRoot().y }) {
                    Box(Modifier.fillMaxWidth().height(24.dp))
                    SuggestionList("a", List(20) { "row $it" }, { it }, Modifier.height(200.dp)) { _, row ->
                        Box(Modifier.fillMaxWidth().height(50.dp).onGloballyPositioned { tops[row] = it.positionInRoot().y })
                    }
                }
            }
        }
        settle()
        return tops.getValue("panel")
    }

    private fun settle() {
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(100))
        val screen = activity.window.decorView
        screen.draw(Canvas(Bitmap.createBitmap(screen.width, screen.height, Bitmap.Config.ARGB_8888)))
    }

    private fun drag(fromY: Float, distance: Float, atItsEnd: () -> Unit = {}) {
        val down = SystemClock.uptimeMillis()
        fun send(action: Int, y: Float) {
            val touch = MotionEvent.obtain(down, SystemClock.uptimeMillis(), action, 100f, y, 0)
            activity.window.decorView.dispatchTouchEvent(touch)
            touch.recycle()
            settle()
        }
        send(MotionEvent.ACTION_DOWN, fromY)
        for (step in 1..STEPS) send(MotionEvent.ACTION_MOVE, fromY + distance * step / STEPS)
        send(MotionEvent.ACTION_MOVE, fromY + distance)
        atItsEnd()
        send(MotionEvent.ACTION_UP, fromY + distance)
    }

    @Test
    fun pullingTheHandleDownMovesThePanelAndClosesSearch() {
        val rest = show()
        drag(rest + 12f, 180f) {
            assertFollowed(180f, rest)
            assertFalse(host.wantsKeyboard)
            assertEquals("the keyboard's room stays while it leaves", ROOM, pull.heldRoom)
            assertEquals(0, host.dismissed)
        }
        assertEquals(1, host.dismissed)
    }

    private fun assertFollowed(finger: Float, rest: Float) {
        val lost = finger - (tops.getValue("panel") - rest)
        assertTrue("the panel fell $lost behind the finger", lost in 0f..TOUCH_SLOP)
    }

    @Test
    fun thePanelRisesToWhereTheKeyboardWillBeAndHandsOverToIt() {
        host.keyboardRoom = 0
        pull.open(ROOM)
        assertEquals("it rises before the keyboard moves", ROOM, pull.heldRoom)
        host.keyboardRoom = ROOM
        host.settling!!.complete(Unit)
        assertEquals("the keyboard holds it now", 0, pull.heldRoom)
    }

    @Test
    fun thePanelComesBackDownWhenNoKeyboardCame() {
        host.keyboardRoom = 0
        pull.open(ROOM)
        host.settling!!.complete(Unit)
        assertEquals(0, pull.heldRoom)
    }

    @Test
    fun aClosedOrFirstSearchDoesNotRiseOnItsOwn() {
        pull.open(0)
        assertEquals(0, pull.heldRoom)
        pull.close()
        pull.open(ROOM)
        assertEquals(0, pull.heldRoom)
    }

    @Test
    fun theRoomIsKeptPerWindowAndForgottenWhenNoKeyboardCame() {
        val rooms = KeyboardRoom()
        val tall = IntSize(1080, 2340)
        rooms.settled(tall, 900)
        assertEquals(900, rooms.expected(tall))
        assertEquals(0, rooms.expected(IntSize(2340, 1080)))
        rooms.forget(tall)
        assertEquals(0, rooms.expected(tall))
    }

    @Test
    fun aShortPullComesBackWithTheKeyboard() {
        val rest = show()
        drag(rest + 12f, 70f)
        settle()
        assertEquals(0, host.dismissed)
        assertEquals(rest, tops.getValue("panel"))
        assertTrue(host.wantsKeyboard)
        assertEquals(ROOM, pull.heldRoom)
        host.settling!!.complete(Unit)
        assertEquals(0, pull.heldRoom)
        drag(rest + 12f, -70f)
        assertEquals(rest, tops.getValue("panel"))
    }

    @Test
    fun theSuggestionsScrollFirstAndPullThePanelOnlyFromTheirTop() {
        val rest = show()
        val list = rest + 100f
        drag(list, -90f)
        assertEquals(rest, tops.getValue("panel"))
        assertTrue(tops.getValue("row 1") < rest + 24f)
        drag(list, 60f)
        assertEquals("the list still had rows above", rest, tops.getValue("panel"))
        assertTrue(host.wantsKeyboard)
        drag(list, 300f)
        assertEquals(1, host.dismissed)
    }

    @Test
    fun aPullThatStartsOnTheSuggestionsFollowsTheFingerToo() {
        val rest = show()
        drag(rest + 100f, 100f) { assertFollowed(100f, rest) }
    }

    @Test
    fun aDisplaySizeChangedWhileSearchIsOpenKeepsThePullAndItsThresholdsRight() {
        var density by mutableStateOf(1f)
        var dismissed = 0
        val seen = mutableListOf<SearchPull>()
        open()
        activity.setContent {
            CompositionLocalProvider(LocalDensity provides Density(density)) { seen += rememberSearchPull(1L) { dismissed += 1 } }
        }
        settle()
        seen.last().drag(150f)
        density = 3f
        settle()
        assertEquals("the pull under way is kept", 1, seen.distinct().size)
        assertEquals(150f, seen.last().offset)
        assertEquals(50f, seen.last().pull)
        seen.last().release(0f)
        assertEquals("50 dp is a short pull", 0, dismissed)
    }

    private enum class Step { Down, FarDown, Up, LetGo, Flick, KeyboardSettles, KeyboardIsGone, Closes, GlideEnds }

    @Test
    fun noOrderOfEventsLeavesThePanelMovedOrTheKeyboardMissing() {
        fun play(steps: List<Step>, opens: Boolean) {
            val host = Host(if (opens) 0 else ROOM, glides = true)
            val pull = SearchPull(CoroutineScope(Dispatchers.Unconfined), host)
            if (opens) pull.open(ROOM)
            var closed = false
            var touched = false
            var held = false
            for (step in steps) {
                val before = pull.offset to pull.heldRoom
                when (step) {
                    Step.Down -> pull.drag(20f)
                    Step.FarDown -> pull.drag(200f)
                    Step.Up -> pull.drag(-60f)
                    Step.LetGo -> pull.release(0f)
                    Step.Flick -> pull.release(1000f)
                    Step.KeyboardSettles -> if (host.wantsKeyboard) { host.keyboardRoom = ROOM; host.settling?.complete(Unit) }
                    Step.KeyboardIsGone -> if (!host.wantsKeyboard) host.keyboardRoom = 0
                    Step.Closes -> { pull.close(); closed = true }
                    Step.GlideEnds -> host.gliding?.complete(Unit)
                }
                assertTrue("$opens $steps", pull.offset >= 0f && pull.heldRoom in 0..ROOM)
                val moves = step in listOf(Step.Down, Step.FarDown, Step.Up)
                val letsGo = step in listOf(Step.LetGo, Step.Flick)
                if (closed || held && !moves && !letsGo) assertEquals("$opens $steps", before, pull.offset to pull.heldRoom)
                touched = touched || moves || letsGo
                held = moves || held && !letsGo
                if (host.dismissed > 0) return
            }
            if (closed) return
            if (touched) pull.release(0f)
            if (host.dismissed > 0) return
            repeat(4) {
                host.gliding?.complete(Unit)
                host.settling?.complete(Unit)
            }
            assertTrue("$opens $steps", host.wantsKeyboard)
            assertEquals("$opens $steps", 0f, pull.offset)
            assertEquals("$opens $steps", 0, pull.heldRoom)
        }
        var walks = listOf(emptyList<Step>())
        repeat(LONGEST_WALK) {
            walks = walks.flatMap { walk -> Step.entries.map { walk + it } }
            for (walk in walks) for (opens in listOf(false, true)) play(walk, opens)
        }
    }

    @Test
    fun everyGrabHandleCanBeDragged() {
        val handle = Regex("""size\(32\.dp, 4\.dp\)|width\(32\.dp\)\s*\.height\(4\.dp\)""")
        val drawn = File("src/main/kotlin").walkTopDown().filter { it.extension == "kt" }.associate { it.name to it.readText() }.filterValues(handle::containsMatchIn)
        assertEquals(setOf("PeekLayer.kt", "SearchSheet.kt"), drawn.keys)
        for ((name, source) in drawn) assertTrue("$name draws a grab handle that does nothing", Regex("""\.(draggable|pullsDown)\(""").containsMatchIn(source))
    }

    private companion object {
        const val ROOM = 300
        const val STEPS = 10
        const val TOUCH_SLOP = 24f
        const val LONGEST_WALK = 5
    }
}
