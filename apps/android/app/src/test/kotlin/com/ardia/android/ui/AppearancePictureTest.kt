package com.ardia.android.ui

import android.app.Application
import android.graphics.Bitmap
import android.graphics.Canvas
import android.os.Looper
import android.view.ViewGroup
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import com.ardia.android.theme.ArdiaRustTheme
import com.ardia.android.theme.ThemeChoice
import com.ardia.design.Spacing
import java.time.Duration
import org.junit.Assert.assertEquals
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
class AppearancePictureTest {
    @get:Rule
    val frames = ComposeFrames()

    private data class BarColors(val bar: String, val field: String, val newTab: String?)

    private val activity = Robolectric.buildActivity(ComponentActivity::class.java).setup().get()

    private fun drawn(content: @Composable () -> Unit): Bitmap {
        activity.setContent(content = content)
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(100))
        val view = activity.findViewById<ViewGroup>(android.R.id.content).getChildAt(0)
        return Bitmap.createBitmap(view.width, view.height, Bitmap.Config.ARGB_8888).also { view.draw(Canvas(it)) }
    }

    private fun Bitmap.at(x: Float, y: Float): Int = getPixel((x * DENSITY).toInt(), (y * DENSITY).toInt())

    private fun Int.hex() = "#%08x".format(this)

    private fun drawnBar(choice: ThemeChoice, page: Int): Bitmap = drawn {
        ArdiaRustTheme(choice, pageTone = page) {
            PageBarTheme {
                Box(Modifier.background(Color(page))) {
                    PageBar(PageBarModel("ardia.dev", null, null, false, false, 1, 0f, false), emptyList(), {}, {}, {}, {}, {}, {}, {}, {})
                }
            }
        }
    }

    private fun realBar(choice: ThemeChoice, page: Int): BarColors {
        val bar = drawnBar(choice, page)
        val middle = Bar.height.value / 2
        return BarColors(
            bar = bar.at(WIDTH / 2, 2f).hex(),
            field = bar.at(WIDTH * 0.6f, middle).hex(),
            newTab = bar.at(WIDTH - Bar.pad.value - Bar.touchTarget.value / 2, middle - 14f).hex(),
        )
    }

    private fun preview(choice: ThemeChoice): Pair<BarColors, Int> {
        val picture = drawn { ArdiaRustTheme(choice) { AppearancePreviewCard(choice) } }
        val colors = BarColors(
            bar = picture.at(WIDTH / 2, 146f).hex(),
            field = picture.at(WIDTH * 0.6f, 125f).hex(),
            newTab = picture.at(WIDTH - Spacing.page.value - 26f, 114f).hex(),
        )
        return colors to picture.at(WIDTH / 2, 12f)
    }

    private fun thumb(choice: ThemeChoice): Pair<BarColors, Int> {
        val picture = drawn { ArdiaRustTheme(choice) { StyleThumb(choice, MaterialTheme.colorScheme, Color.Red) } }
        val colors = BarColors(
            bar = picture.at(WIDTH / 2, 48f).hex(),
            field = picture.at(WIDTH / 2, 57f).hex(),
            newTab = picture.at(WIDTH - 12f, 57f).hex().takeIf { !choice.material },
        )
        return colors to picture.at(WIDTH / 2, 3f)
    }

    private val classicChoices = listOf("light", "dark").flatMap { scheme ->
        listOf("neutral", "plum").flatMap { color ->
            listOf(true, false).flatMap { matches ->
                listOf("none", "bar", "plus").map { tint ->
                    ThemeChoice(color, false, scheme, material = false, barMatchesPage = matches, barTint = tint)
                }
            }
        }
    }

    private val choices = classicChoices + listOf("light", "dark").map { ThemeChoice("plum", false, it, material = true) }

    @Test
    fun thePreviewShowsTheBarInTheColoursTheBrowserDraws() {
        for (choice in choices) {
            val (picture, page) = preview(choice)
            assertEquals("$choice", realBar(choice, page), picture)
        }
    }

    @Test
    fun theStylePicturesShowTheBarInTheColoursTheBrowserDraws() {
        for (choice in choices) {
            val (picture, page) = thumb(choice)
            val real = realBar(choice, page)
            assertEquals("$choice", if (choice.material) real.copy(newTab = null) else real, picture)
        }
    }

    @Test
    fun matchingThePageAndTintingTheBarAreVisibleInThePreview() {
        val plain = ThemeChoice("plum", false, "dark", material = false, barMatchesPage = false)
        val shown = listOf(plain, plain.copy(barMatchesPage = true), plain.copy(barTint = "bar"), plain.copy(barTint = "plus")).map { preview(it).first }
        assertEquals("$shown", shown.size, shown.toSet().size)
    }

    @Test
    fun thePageShowsBetweenTheBarsControlsInClassicOnly() {
        val page = Color.Red.toArgb()
        for (choice in choices) {
            val betweenTabsAndAddress = Bar.pieceEdge + Bar.touchTarget + Bar.pieceGap / 2
            val between = drawnBar(choice, page).at(betweenTabsAndAddress.value, Bar.height.value / 2)
            assertEquals("$choice", !choice.material, between == page)
        }
    }

    private companion object {
        const val DENSITY = 2f
        const val WIDTH = 400f
    }
}
