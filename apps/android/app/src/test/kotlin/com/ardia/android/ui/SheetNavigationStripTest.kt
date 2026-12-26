package com.ardia.android.ui

import android.app.Application
import android.graphics.Bitmap
import android.graphics.Canvas
import android.os.Looper
import android.view.ViewGroup
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.verticalScroll
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.unit.dp
import androidx.core.graphics.Insets
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import java.io.File
import java.time.Duration
import org.junit.After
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
class SheetNavigationStripTest {
    @get:Rule
    val frames = ComposeFrames()

    private val controller = Robolectric.buildActivity(ComponentActivity::class.java).setup()
    private val activity = controller.get()

    @After
    fun closeTheActivitySoTheNextTestRedraws() {
        controller.pause().stop().destroy()
        shadowOf(Looper.getMainLooper()).idle()
    }

    private fun solidRows(top: Int, navigation: Int, scroll: Int?, buttons: Int = navigation): Int {
        activity.setContent {
            Box(Modifier.fillMaxSize().background(Color.White)) {
                val sheet = Modifier.offset(y = top.dp).fillMaxWidth().solidNavigationStrip(Color.Blue)
                Box(if (scroll == null) sheet else sheet.verticalScroll(ScrollState(scroll))) {
                    Box(Modifier.fillMaxWidth().height(CONTENT.dp).background(Color.Red))
                }
            }
        }
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(100))
        val view = activity.findViewById<ViewGroup>(android.R.id.content).getChildAt(0)
        val insets = WindowInsetsCompat.Builder()
            .setInsets(WindowInsetsCompat.Type.navigationBars(), Insets.of(0, 0, 0, navigation))
            .setInsets(WindowInsetsCompat.Type.tappableElement(), Insets.of(0, 0, 0, buttons))
            .build()
        ViewCompat.dispatchApplyWindowInsets(view, insets)
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(100))
        val picture = Bitmap.createBitmap(view.width, view.height, Bitmap.Config.ARGB_8888).also { view.draw(Canvas(it)) }
        val rows = (0 until picture.height).map { picture.getPixel(picture.width / 2, it) }
        val solid = rows.takeLastWhile { it == Color.Blue.toArgb() }.size
        assertEquals("rows show everywhere above the strip, top=$top", Color.Red.toArgb(), rows[rows.size - solid - 1])
        assertEquals("nothing else is covered, top=$top", solid, rows.count { it == Color.Blue.toArgb() })
        return solid
    }

    @Test
    fun rowsNeverShowBehindTheNavigationButtonsWhereverTheSheetRests() {
        for (top in listOf(0, 100, 400, 700)) {
            for (scroll in listOf(null, 0, 200)) assertEquals("top=$top scroll=$scroll", 96, solidRows(top, navigation = 96, scroll))
        }
    }

    @Test
    fun aSheetThatAlreadyClearsTheButtonsIsLeftAlone() {
        for (scroll in listOf(null, 0, 200)) assertEquals(0, solidRows(top = 100, navigation = 0, scroll))
    }

    @Test
    fun rowsShowBehindTheGestureHandleWhereverTheSheetRests() {
        for (top in listOf(0, 100, 400, 700)) {
            for (scroll in listOf(null, 0, 200)) {
                assertEquals("top=$top scroll=$scroll", 0, solidRows(top, navigation = 48, scroll, buttons = 0))
                assertEquals("the insets reach the sheet, top=$top scroll=$scroll", 48, solidRows(top, navigation = 48, scroll))
            }
        }
    }

    @Test
    fun everySheetRunsToTheBottomOfTheScreenAndDrawsTheStrip() {
        val open = File("src/main/kotlin/com/ardia/android").walkTopDown().filter { it.extension == "kt" }.flatMap { file ->
            file.readText().split(Regex("""(?m)^(?=(?:private |internal )?fun )"""))
                .filter { "ModalBottomSheet(" in it && (".solidNavigationStrip(" !in it || "contentWindowInsets = { sheetInsets() }" !in it) }
                .map { "${file.name}: ${it.lineSequence().first()}" }
        }.toList()
        assertEquals("Pass contentWindowInsets = { sheetInsets() } to the sheet and add Modifier.solidNavigationStrip(...) to its content.", emptyList<String>(), open)
    }

    private companion object {
        const val CONTENT = 1200
    }
}
