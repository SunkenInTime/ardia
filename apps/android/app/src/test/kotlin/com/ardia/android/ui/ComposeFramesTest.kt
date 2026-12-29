package com.ardia.android.ui

import android.app.Application
import android.os.Looper
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.AndroidUiDispatcher
import java.io.File
import java.time.Duration
import kotlin.coroutines.ContinuationInterceptor
import kotlin.coroutines.EmptyCoroutineContext
import kotlinx.coroutines.CoroutineDispatcher
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.FixMethodOrder
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.junit.runners.MethodSorters
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

@FixMethodOrder(MethodSorters.NAME_ASCENDING)
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = Application::class)
class ComposeFramesTest {
    @get:Rule
    val frames = ComposeFrames()

    private var wanted by mutableIntStateOf(0)
    private var drawn = -1

    private fun drawsAChangeAndEndsWithWorkWaiting() {
        Robolectric.buildActivity(ComponentActivity::class.java).setup().get().setContent {
            val now = wanted
            SideEffect { drawn = now }
        }
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(50))
        wanted = 1
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(50))
        assertEquals(1, drawn)
        checkNotNull(AndroidUiDispatcher.Main[ContinuationInterceptor] as? CoroutineDispatcher).dispatch(EmptyCoroutineContext) {}
    }

    @Test
    fun aTestThatEndsWithWorkWaiting() = drawsAChangeAndEndsWithWorkWaiting()

    @Test
    fun bTheNextTestStillDraws() = drawsAChangeAndEndsWithWorkWaiting()

    @Test
    fun everyTestThatShowsComposeStartsWithFreshFrames() {
        val without = File("src/test/kotlin").walkTopDown().filter { it.name.endsWith("Test.kt") && lacksTheRule(it.readText()) }.map { it.name }.toList()
        assertEquals("Add @get:Rule val frames = ComposeFrames().", emptyList<String>(), without)
    }

    @Test
    fun theGuardLooksForTheCallAndTheAnnotatedRule() {
        val shows = listOf("activity.setContent { }", "view.setContent(parent) { }", "setContent\n{ }")
        for (call in shows) {
            assertTrue(call, lacksTheRule("class A {\n    $call\n}\n"))
            assertTrue("a rule JUnit never runs, $call", lacksTheRule("class A {\n    val frames = ComposeFrames()\n    $call\n}\n"))
            for (end in listOf("\n", "\r\n")) assertFalse(call, lacksTheRule("class A {\n    @get:Rule\n    val frames = ComposeFrames()\n    $call\n}\n".replace("\n", end)))
        }
        assertFalse("an import alone", lacksTheRule("import androidx.activity.compose.setContent\n"))
    }

    private fun lacksTheRule(source: String) = SHOWS_COMPOSE.containsMatchIn(source) && !RULE.containsMatchIn(source)

    private companion object {
        val SHOWS_COMPOSE = Regex("""\bsetContent\s*[({]""")
        val RULE = Regex("""@get:Rule\s+val frames = ComposeFrames\(\)""")
    }
}
