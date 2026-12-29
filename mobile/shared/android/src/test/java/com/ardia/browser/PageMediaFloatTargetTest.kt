package com.ardia.browser

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test

class PageMediaFloatTargetTest {
    private fun video(playback: Int, element: Int = 1, frame: String = "frame123", page: String = "page") = mapOf<String, Any?>("pageId" to page, "frame" to frame, "element" to element, "playback" to playback, "hasVideo" to true, "isFullscreen" to true, "state" to "playing")

    @Test
    fun pausePlaySkipAndPauseFollowTheSameFloatingElementAcrossRenewedPlaybackIdentity() {
        val target = PageMediaFloatTarget()
        target.enter(video(1))
        val scope = target.generation
        assertEquals(1, target.command("page", scope)!!.playback)
        target.update(video(1) + ("state" to "paused"))
        target.update(video(2))
        assertEquals(2, target.command("page", scope)!!.playback)
        assertEquals(2, target.command("page", scope)!!.playback)
        target.update(video(2) + ("state" to "paused"))
        assertEquals(2, target.command("page", scope)!!.playback)
    }

    @Test
    fun aReplacementElementOrFrameCannotInheritTheOldFloatingControls() {
        for (replacement in listOf(video(2, element = 2), video(2, frame = "other123"))) {
            val target = PageMediaFloatTarget()
            target.enter(video(1))
            val old = target.generation
            target.update(replacement)
            assertNull(target.command("page", old))
            target.enter(replacement)
            assertNull(target.command("page", old))
            assertNotNull(target.command("page", target.generation))
        }
    }

    @Test
    fun aDeferredCloseKeepsItsOldElementUntilStopAndCannotRetireANewWindow() {
        val target = PageMediaFloatTarget()
        target.enter(video(1))
        val old = target.command("page", target.generation)!!
        target.deferClose("page")
        assertNull(target.command("page", old.generation))
        target.enter(video(2, element = 2))
        val fresh = target.command("page", target.generation)!!
        assertEquals(old, target.consumeClose("page"))
        assertNull(target.consumeClose("page"))
        target.retire(old)
        assertEquals(fresh, target.command("page", fresh.generation))
    }

    @Test
    fun returningFromAStartedExitConsumesTheDeferredTargetWithoutRetiringOtherPages() {
        val target = PageMediaFloatTarget()
        target.enter(video(1))
        val old = target.command("page", target.generation)!!
        target.deferClose("page")
        assertEquals(old, target.consumeClose("page"))
        assertNull(target.consumeClose("page"))
        target.enter(video(3, page = "other"))
        target.clear("page")
        assertNotNull(target.command("other", target.generation))
    }

    @Test
    fun anUnrelatedPageCannotReplaceTheBoundElementAndInvalidReportsDisableCommands() {
        val target = PageMediaFloatTarget()
        target.enter(video(1))
        target.update(video(9, page = "unrelated"))
        assertEquals(1, target.command("page", target.generation)!!.playback)
        target.update(video(2) + ("hasVideo" to false))
        assertNull(target.command("page", target.generation))
        target.update(video(2))
        assertEquals(2, target.command("page", target.generation)!!.playback)
        target.clear("page")
        assertNull(target.command("page", target.generation))
    }
}
