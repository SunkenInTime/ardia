package com.ardia.browser

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test

class PageMediaFloatLifecycleTest {
    private class Bench {
        val target = PageMediaFloatTarget()
        val paused = ArrayList<PageMediaFloatTarget.Selection>()
        val returned = ArrayList<PageMediaFloatTarget.Selection>()
        val rule = PageMediaFloat({ true }, { true }, { 15 }, false, object : PageMediaFloat.Io {
            override fun enter(params: PageMediaFloatParams) = true
            override fun params(params: PageMediaFloatParams) = true
            override fun exitFullscreen(pageId: String) = Unit
            override fun closeWindow() = Unit
            override fun outcome(outcome: PageMediaFloat.Outcome, isPrivate: Boolean) = Unit
            override fun floatingChanged(pageIds: Set<String>) = Unit
            override fun pause(pageId: String) { target.consumeClose(pageId)?.let(paused::add) }
            override fun returned(pageId: String) { target.consumeClose(pageId)?.let(returned::add) }
        })

        fun enter(element: Int) {
            rule.media("page", PageMediaFloat.Video(true, 1.0, false))
            rule.fullscreenShown("page")
            rule.request("page")
            rule.modeChanged(true, PageMediaFloat.Stage.Resumed)
            target.enter(mapOf("pageId" to "page", "frame" to "frame123", "element" to element, "playback" to element, "hasVideo" to true, "isFullscreen" to true, "state" to "playing"))
        }

        fun exit(stage: PageMediaFloat.Stage) {
            target.deferClose("page")
            rule.modeChanged(false, stage)
        }
    }

    @Test
    fun startedThenStoppedConsumesTheCapturedCloseTargetOnce() {
        val bench = Bench()
        bench.enter(1)
        val scope = bench.target.generation
        bench.exit(PageMediaFloat.Stage.Started)
        assertNull(bench.target.command("page", scope))
        assertEquals(0, bench.paused.size)
        bench.rule.stopped(false)
        bench.rule.stopped(false)
        assertEquals(1, bench.paused.size)
        assertEquals(scope, bench.paused.single().generation)
    }

    @Test
    fun startedThenResumedExpandsWithoutPausingAndOldCloseCannotConsumeANewWindow() {
        val resumed = Bench()
        resumed.enter(1)
        resumed.exit(PageMediaFloat.Stage.Started)
        resumed.rule.resumed()
        resumed.rule.stopped(false)
        assertEquals(0, resumed.paused.size)
        assertEquals(1, resumed.returned.size)
        val replaced = Bench()
        replaced.enter(1)
        val old = replaced.target.generation
        replaced.exit(PageMediaFloat.Stage.Started)
        replaced.enter(2)
        val fresh = replaced.target.generation
        replaced.rule.stopped(true)
        assertEquals(old, replaced.paused.single().generation)
        assertNotNull(replaced.target.command("page", fresh))
    }
}
