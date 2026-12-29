package com.ardia.android.ui

import android.app.Application
import android.graphics.Bitmap
import android.graphics.Canvas
import android.os.Looper
import android.view.ViewGroup
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Box
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.ui.graphics.Color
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
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = Application::class, qualifiers = "w400dp-h800dp-xxxhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class LetterIconTest {
    @get:Rule
    val frames = ComposeFrames()

    private val activity = Robolectric.buildActivity(ComponentActivity::class.java).setup().get()

    private fun inkRows(circle: Int): List<Int> {
        activity.setContent {
            MaterialTheme(lightColorScheme(surfaceContainerHighest = Color.White, onSurfaceVariant = Color.Black)) {
                Box { Monogram("https://hotel.example", circle.dp) }
            }
        }
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(100))
        val view = activity.findViewById<ViewGroup>(android.R.id.content).getChildAt(0)
        val picture = Bitmap.createBitmap(view.width, view.height, Bitmap.Config.ARGB_8888).also { view.draw(Canvas(it)) }
        val side = circle * DENSITY
        return (0 until side).filter { y ->
            (side / 4 until side * 3 / 4).any { x -> picture.getPixel(x, y).let { it ushr 24 == 255 && it and 0xff < 64 } }
        }
    }

    @Test
    fun theLetterSitsInTheMiddleOfEveryCircle() {
        for (circle in listOf(16, 18, 24, 40)) {
            val rows = inkRows(circle)
            val middle = (rows.first() + rows.last() + 1) / 2f
            assertEquals("$circle dp", circle * DENSITY / 2f, middle, circle * DENSITY * 0.04f)
        }
    }

    private companion object {
        const val DENSITY = 4
    }
}
