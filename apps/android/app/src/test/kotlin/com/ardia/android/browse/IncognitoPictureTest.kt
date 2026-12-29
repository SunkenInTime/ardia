package com.ardia.android.browse

import android.app.Application
import android.graphics.Bitmap
import java.io.File
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = Application::class)
class IncognitoPictureTest {
    private val app = RuntimeEnvironment.getApplication()
    private val pictures = TabPictures(app)

    private fun picture() = Bitmap.createBitmap(10, 10, Bitmap.Config.ARGB_8888)

    private fun files() = File(app.filesDir, "pictures").list().orEmpty().toList()

    @Test
    fun onlyANormalTabsPictureBecomesAFile() = runBlocking {
        assertNull(pictures.save("secret", picture(), pictures.imageGeneration, pictures.clears(), isPrivate = true))
        assertNotNull(pictures.cached("secret"))
        assertEquals(emptyList<String>(), files())
        assertEquals("tab.webp", pictures.save("tab", picture(), pictures.imageGeneration, pictures.clears(), isPrivate = false))
        assertEquals(listOf("tab.webp"), files())
    }

    @Test
    fun aPictureStillBeingTakenWhenIncognitoEndsIsNeitherShownNorKept() = runBlocking {
        val clears = pictures.clears()
        val showing = pictures.willShow("pulled", isPrivate = true)
        pictures.forgetPrivate()
        assertNull(pictures.save("secret", picture(), pictures.imageGeneration, clears, isPrivate = true))
        pictures.show("pulled", picture(), showing)
        for (id in listOf("secret", "pulled")) {
            assertNull(id, pictures.cached(id))
            assertNull(id, pictures.load(id, null))
        }
        assertEquals("tab.webp", pictures.save("tab", picture(), pictures.imageGeneration, clears, isPrivate = false))
    }

    @Test
    fun aPictureThatWasOnlyShownLeavesWithIncognitoToo() {
        pictures.show("secret", picture(), pictures.willShow("secret", isPrivate = true))
        pictures.show("tab", picture(), pictures.willShow("tab", isPrivate = false))
        assertNotNull(pictures.cached("secret"))
        pictures.forgetPrivate()
        assertNull(pictures.cached("secret"))
        assertNotNull(pictures.cached("tab"))
    }
}
