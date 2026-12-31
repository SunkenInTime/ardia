package com.ardia.browsing

import com.ardia.browser.PageRequest
import org.junit.Assert.assertEquals
import org.junit.Test

class FileChooserPlanTest {
    private val device = mapOf("docx" to "application/docx", "csv" to "text/comma-separated-values")

    private fun plan(vararg accept: String, capture: Boolean = false) = FileChooserPlan.of(accept.toList(), capture, device::get)

    private fun route(vararg accept: String, capture: Boolean = false) = plan(*accept, capture = capture).route(cameraAllowed = true)

    private fun types(vararg accept: String) = plan(*accept).documentTypes.toList()

    @Test
    fun aSiteThatAsksForTheCameraGetsIt() {
        assertEquals(UploadRoute.Photo, route("image/*", capture = true))
        assertEquals(UploadRoute.Photo, route(".jpg,.png", capture = true))
        assertEquals(UploadRoute.Video, route("video/*", capture = true))
        assertEquals(UploadRoute.Menu, route("image/*", "video/*", capture = true))
    }

    @Test
    fun aSiteThatAlsoTakesOtherFilesKeepsThemInReach() {
        assertEquals(UploadRoute.Menu, route("image/*", ".pdf", capture = true))
        assertEquals(UploadRoute.Menu, route("image/*", ".odd", capture = true))
        assertEquals(UploadRoute.Menu, route("image/*"))
        assertEquals(UploadRoute.Menu, route("video/mp4"))
    }

    @Test
    fun aSiteThatNamesNoPhotoOrVideoGetsTheFileList() {
        assertEquals(UploadRoute.Files, route())
        assertEquals(UploadRoute.Files, route(capture = true))
        assertEquals(UploadRoute.Files, route("*/*", capture = true))
        assertEquals(UploadRoute.Files, route(".pdf", capture = true))
    }

    @Test
    fun cameraOptionsRequireAnAcceptedOutputFormat() {
        for (type in listOf("image/png", ".gif", "video/webm", ".mov")) {
            assertEquals(UploadRoute.Files, route(type))
            assertEquals(UploadRoute.Files, route(type, capture = true))
        }
        val mixed = plan(".png,video/mp4")
        assertEquals(false, mixed.offersPhoto)
        assertEquals(true, mixed.offersVideo)
        assertEquals(UploadRoute.Menu, mixed.route(cameraAllowed = true))
    }

    @Test
    fun refusingTheCameraLeavesTheFileList() {
        for (accept in listOf("image/*", "video/*", "image/*,video/*")) {
            assertEquals(UploadRoute.Files, plan(accept, capture = true).route(cameraAllowed = false))
        }
    }

    @Test
    fun extensionsNarrowTheFileList() {
        assertEquals(listOf("application/pdf"), types(".pdf"))
        assertEquals(listOf("application/pdf", "application/docx"), types(".PDF, .docx"))
        assertEquals(listOf("text/csv", "text/comma-separated-values"), types(".csv"))
        assertEquals(listOf("image/*", "application/pdf"), types("image/*,.pdf"))
    }

    @Test
    fun anExtensionThePhoneDoesNotKnowNeverHidesFiles() {
        assertEquals(listOf("*/*"), types(".odd"))
        assertEquals(listOf("*/*"), types(".pdf,.odd"))
        assertEquals(listOf("*/*"), types())
    }

    @Test
    fun onlyFilesTheSiteAllowsAreHandedOver() {
        val filled = { name: String -> name == "photo" }
        assertEquals(listOf("a"), UploadChoice.of(listOf("a", "b"), listOf("empty"), allowsMultiple = false, filled))
        assertEquals(listOf("a", "b"), UploadChoice.of(listOf("a", "a", "b"), emptyList(), allowsMultiple = true, filled))
    }

    @Test
    fun aDismissedRequestCannotKeepALateCapture() {
        for (dismissed in listOf(false, true)) {
            val answers = mutableListOf<PageRequest.Answer>()
            val request = PageRequest(PageRequest.Kind.FileChooser(listOf("image/*"), false, true), "example.org") { answers.add(it) }
            if (dismissed) request.dismiss()
            assertEquals(!dismissed, request.tryAnswer(PageRequest.Answer.Files(emptyList())))
            assertEquals(false, request.tryAnswer(PageRequest.Answer.Files(emptyList())))
            assertEquals(1, answers.size)
        }
    }

    @Test
    fun aCaptureCountsOnlyOnceTheCameraWroteIt() {
        val filled = { name: String -> name == "video" }
        assertEquals(listOf("video"), UploadChoice.of(listOf("unreadable"), listOf("video"), allowsMultiple = false, filled))
        assertEquals(listOf("video"), UploadChoice.of(emptyList(), listOf("photo", "video"), allowsMultiple = false, filled))
        assertEquals(listOf("video"), UploadChoice.of(listOf("video"), listOf("photo", "video"), allowsMultiple = false, filled))
        assertEquals(emptyList<String>(), UploadChoice.of(emptyList(), listOf("photo"), allowsMultiple = false, filled))
    }
}
