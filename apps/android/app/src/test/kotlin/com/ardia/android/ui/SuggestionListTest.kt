package com.ardia.android.ui

import android.app.Application
import android.os.Looper
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.height
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.unit.dp
import java.time.Duration
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = Application::class)
class SuggestionListTest {
    @get:Rule
    val frames = ComposeFrames()

    private var results by mutableStateOf(SearchRows("hell", listOf("hell", "page 1", "page 2")))
    private val tops = mutableMapOf<String, Float>()

    private fun settle() = shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(100))

    private fun topOf(row: String): Float? {
        settle()
        return tops[row]
    }

    @Test
    fun theFirstRowStaysInViewWhenTheRowsChange() {
        Robolectric.buildActivity(ComponentActivity::class.java).setup().get().setContent {
            SuggestionList(results.query, results.shown(results.query, incognito = false), { it }, Modifier.height(340.dp)) { _, row ->
                Box(Modifier.height(56.dp).onGloballyPositioned { tops[row] = it.positionInRoot().y })
            }
        }
        assertEquals(0f, topOf("hell"))

        results = results.copy(merged = results.local + listOf("hello", "helmet", "hello google", "helmet shop"))
        assertEquals(0f, topOf("hell"))

        results = results.followedBy("hello", listOf("hello", "page 1", "page 2")) { it }
        assertEquals("hell", results.shown("hello", incognito = false).last())
        assertEquals(0f, topOf("hello"))

        results = results.copy(merged = listOf("hello kitty", "hello", "page 1", "page 2", "hello google", "hello fresh", "hello world"))
        assertEquals(0f, topOf("hello kitty"))
    }
}
