package com.ardia.android.ui

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class StartupCoverTest {
    private val ui = File("src/main/kotlin/com/ardia/android/ui")
    private val root = ui.resolve("AppRoot.kt").readText()

    @Test
    fun firstDrawIsReleasedOnReadyFailureOrTimeout() {
        val splash = root.substringAfter("if (starting) {").substringBefore("when (val state = launch)")
        assertTrue("OnPreDrawListener { false }" in splash)
        assertTrue("addOnPreDrawListener(hold)" in splash)
        val cleanup = splash.substringAfter("onDispose {", "").substringBefore("}")
        assertTrue("removeOnPreDrawListener(hold)" in cleanup && "view.invalidate()" in cleanup)
        assertTrue("if (launch != Launch.Opening) SideEffect { starting = false }" in splash)
        assertTrue("delay(MAX_SPLASH_MILLIS)\n            starting = false" in splash)
        assertTrue("MAX_SPLASH_MILLIS = 3_000L" in root)
    }

    @Test
    fun failureWinsEvenAfterCommitAndCommitOnlyStartsFrameWait() {
        for (commits in listOf(0L, 1L, Long.MAX_VALUE)) {
            assertEquals(RestorePhase.Failed, restorePhase(true, commits))
            val expected = if (commits == 0L) RestorePhase.Waiting else RestorePhase.AwaitFrame
            assertEquals(expected, restorePhase(false, commits))
        }
    }

    @Test
    fun onlyTheOriginalBrowsingTabCanStayCoveredWithoutAnOutstandingRequest() {
        for (phase in RestorePhase.entries) {
            for (request in listOf(false, true)) {
                for (browsing in listOf(false, true)) {
                    for (selection in listOf(null, "other", "original")) {
                        val expected = when {
                            request || !browsing -> false
                            phase == RestorePhase.Failed -> false
                            else -> selection == "original"
                        }
                        assertEquals(expected, phase.cover(true, false, browsing, selection, "original", request) == RestoreCover.Picture)
                    }
                }
            }
        }
    }

    @Test
    fun previewEndsAtFrameHandoffAndNeverAppearsForPrivateTabs() {
        fun preview(restoring: Boolean, isPrivate: Boolean) =
            RestorePhase.AwaitFrame.cover(restoring, isPrivate, true, "tab", "tab", false)

        assertEquals(RestoreCover.Picture, preview(restoring = true, isPrivate = false))
        assertEquals(RestoreCover.Hidden, preview(restoring = false, isPrivate = false))
        for (phase in RestorePhase.entries) {
            assertTrue(phase.cover(true, true, true, "tab", "tab", false) != RestoreCover.Picture)
        }
    }

    @Test
    fun frameWaitIsCancellableAndCannotRestartTheDeadline() {
        val restore = root.substringAfter("val cover = restoreState.cover(").substringBefore("val fullscreen")
            .replace(Regex("\\s+"), " ")
        assertTrue("if (cover == RestoreCover.Hidden) { SideEffect { restoring = false }" in restore)
        assertTrue("LaunchedEffect(browser) { delay(RESTORE_PREVIEW_MILLIS) restoring = false }" in restore)
        assertTrue("RESTORE_PREVIEW_MILLIS = 3_000L" in root)
        assertTrue("restoreState == RestorePhase.AwaitFrame" in restore)
        assertTrue("awaitWebViewDrawn(browser.shownPage, restoredId) restoring = false" in restore)
    }
}
