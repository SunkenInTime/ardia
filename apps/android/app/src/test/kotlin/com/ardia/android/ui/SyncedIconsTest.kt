package com.ardia.android.ui

import android.app.Application
import android.graphics.Bitmap
import android.graphics.Canvas
import android.os.Looper
import android.view.ViewGroup
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import com.ardia.mobile.ViewPinned
import com.ardia.mobile.ViewProfile
import java.time.Duration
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
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = Application::class, qualifiers = "w400dp-h800dp-xhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class SyncedIconsTest {
    @get:Rule
    val frames = ComposeFrames()

    private val activity = Robolectric.buildActivity(ComponentActivity::class.java).setup().get()

    private fun drawn(content: @Composable () -> Unit): Bitmap {
        activity.setContent { MaterialTheme { content() } }
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(100))
        val view = activity.findViewById<ViewGroup>(android.R.id.content).getChildAt(0)
        return Bitmap.createBitmap(view.width, view.height, Bitmap.Config.ARGB_8888).also { view.draw(Canvas(it)) }
    }

    private fun space(id: Int, icon: String?) =
        ViewProfile("s$id", "Space $id", null, icon, false, null, emptyList(), emptyList(), ViewPinned(emptyList(), emptyList()), emptyList(), emptyList(), "s$id")

    private fun switcher(vararg icons: String?): Bitmap =
        drawn { SpaceSwitcher(icons.mapIndexed(::space), "none") {} }

    private fun picked(icon: String?): Boolean {
        var fellBack = false
        drawn { Box(Modifier.size(24.dp)) { PickedIcon(icon, 20.dp, Color.Black) { fellBack = true } } }
        return !fellBack
    }

    @Test
    fun theSwitcherTellsSpacesWithEmojiIconsApart() {
        val fallback = switcher(null)
        val icons = listOf("🚀", "👨‍💻", "🧘‍♂️", "🇵🇱", "👋🏿", "1️⃣", "symbol:star.fill", "symbol:lock.fill")
        for (icon in icons) assertFalse("$icon looks like no icon", switcher(icon).sameAs(fallback))
        assertTrue(switcher("Work").sameAs(fallback))
    }

    @Test
    fun anIconThisPhoneDoesNotKnowLooksLikeNoIconAndNeverLikeText() {
        val fallback = switcher(null)
        val unknown = listOf(
            "symbol:no.such.symbol", "symbol:", "symbol:symbol:star.fill", "SYMBOL:star.fill", "ardia-icon:star", "future:🚀", "lucide/rocket", "no.such.symbol",
            "Work", "é", "🚀🚀", "\u0000", "\u202Eabc", "{\"kind\":\"emoji\"}", "https://example.com/icon.png", "x".repeat(100_000), "👨‍".repeat(50_000),
        )
        for (icon in unknown) assertTrue(icon.take(40), switcher(icon).sameAs(fallback))
    }

    @Test
    fun anIconNeverChangesTheSizeOfTheSwitcher() {
        val sizes = listOf(null, "🚀", "👨‍👩‍👧‍👦", "symbol:star.fill").map { icon -> switcher(icon, icon).let { it.width to it.height } }
        assertEquals(1, sizes.toSet().size)
    }

    @Test
    fun rowsTilesAndGroupsShareTheRule() {
        for (icon in listOf("🚀", "👨‍💻", "star.fill", "symbol:star.fill")) assertTrue(icon, picked(icon))
        for (icon in listOf(null, "", "Work", "🚀🚀", "https://example.com/icon.png", "symbol:no.such.symbol", "symbol:square.stack.fill")) assertFalse("$icon", picked(icon))
    }
}
