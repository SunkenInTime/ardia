package com.ardia.android.browse

import android.app.Application
import android.graphics.Bitmap
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = Application::class)
class PulledPictureTest {
    private val pictures = TabPictures(RuntimeEnvironment.getApplication())

    private fun picture(width: Int) = Bitmap.createBitmap(width, 10, Bitmap.Config.ARGB_8888)

    private fun shownWidth() = pictures.cached("t1")?.width

    @Test
    fun theNewestSwipesPictureStaysWhicheverIsReadyFirst() {
        for ((olderFirst, newest) in listOf(true to 20, false to 40)) {
            val older = pictures.willShow("t1", isPrivate = false)
            val newer = pictures.willShow("t1", isPrivate = false)
            val ready = listOf(newest - 1 to older, newest to newer)
            for ((width, showing) in if (olderFirst) ready else ready.reversed()) pictures.show("t1", picture(width), showing)
            assertEquals("the older one first: $olderFirst", newest, shownWidth())
        }
    }

    @Test
    fun aPictureThatWasSavedMeanwhileStays() = runBlocking {
        val swipe = pictures.willShow("t1", isPrivate = false)
        pictures.save("t1", picture(3), pictures.imageGeneration, pictures.clears(), isPrivate = false)
        pictures.show("t1", picture(1), swipe)
        assertEquals(3, shownWidth())
    }

    @Test
    fun aClosedTabGetsNoPicture() = runBlocking {
        val swipes = listOf(pictures.willShow("t1", isPrivate = false), pictures.willShow("t1", isPrivate = false))
        pictures.forget("t1")
        for (swipe in swipes) pictures.show("t1", picture(1), swipe)
        assertEquals(null, shownWidth())
        val swipe = pictures.willShow("t1", isPrivate = false)
        pictures.clear()
        pictures.show("t1", picture(1), swipe)
        assertEquals(null, shownWidth())
    }
}
