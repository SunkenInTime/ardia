package com.ardia.browser

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class FullscreenScrollRestoreTest {
    @Test
    fun pictureInPictureExitDefersUntilReturningFromPictureInPicture() {
        val plan = FullscreenScrollPlan()
        plan.enterFullscreen(x = 12, y = 1800, generation = 1L)
        plan.pictureInPictureChanged(floating = true, generation = 1L, nowMs = 100L)

        val exitInPip = plan.exitFullscreen(generation = 1L, nowMs = 200L)
        assertFalse(exitInPip.checkNow)
        assertFalse(exitInPip.observeLayout)
        assertEquals(FullscreenScrollPlan.Phase.WaitingForForeground, plan.currentPhase)
        assertNull(plan.check(currentScrollY = 0, generation = 1L, inFullscreen = false, nowMs = 5_000L).scrollTo)

        val leftPip = plan.pictureInPictureChanged(floating = false, generation = 1L, nowMs = 5_500L)
        assertTrue(leftPip.checkNow)
        assertTrue(leftPip.observeLayout)
        assertEquals(FullscreenScrollPlan.Phase.Restoring, plan.currentPhase)

        val outcome = plan.check(currentScrollY = 0, generation = 1L, inFullscreen = false, nowMs = 5_500L)
        assertEquals(SavedFullscreenScroll(12, 1800, 1L), outcome.scrollTo)
        assertFalse(outcome.finish)
    }

    @Test
    fun exitWhileHostStoppedWaitsForHostStartWithoutExpiring() {
        val plan = FullscreenScrollPlan()
        plan.enterFullscreen(x = 0, y = 2400, generation = 3L)
        plan.pictureInPictureChanged(floating = true, generation = 3L, nowMs = 100L)
        plan.hostStopped()

        val exited = plan.exitFullscreen(generation = 3L, nowMs = 200L)
        assertFalse(exited.checkNow)
        assertFalse(exited.observeLayout)
        assertEquals(FullscreenScrollPlan.Phase.WaitingForForeground, plan.currentPhase)

        assertNull(plan.check(currentScrollY = 0, generation = 3L, inFullscreen = false, nowMs = 60_000L).scrollTo)
        assertEquals(FullscreenScrollPlan.Phase.WaitingForForeground, plan.currentPhase)

        val resumed = plan.hostStarted(generation = 3L, nowMs = 60_100L)
        assertTrue(resumed.checkNow)
        assertTrue(resumed.observeLayout)
        assertEquals(FullscreenScrollPlan.Phase.Restoring, plan.currentPhase)

        val outcome = plan.check(currentScrollY = 0, generation = 3L, inFullscreen = false, nowMs = 60_100L)
        assertEquals(SavedFullscreenScroll(0, 2400, 3L), outcome.scrollTo)
        assertFalse(outcome.finish)
    }

    @Test
    fun clampedScrollRetriesOnLayoutChangeWithoutOverridingUnrelatedScroll() {
        val plan = FullscreenScrollPlan()
        plan.enterFullscreen(x = 8, y = 2000, generation = 1L)
        plan.exitFullscreen(generation = 1L, nowMs = 1_000L)

        val first = plan.check(currentScrollY = 0, generation = 1L, inFullscreen = false, nowMs = 1_000L)
        assertEquals(SavedFullscreenScroll(8, 2000, 1L), first.scrollTo)
        plan.recordApplied(actualScrollY = 320)

        assertNull(plan.check(currentScrollY = 900, generation = 1L, inFullscreen = false, nowMs = 1_150L).scrollTo)

        val layout = plan.layoutChanged(generation = 1L, nowMs = 1_700L)
        assertTrue(layout.checkNow)
        assertTrue(layout.observeLayout)

        val retried = plan.check(currentScrollY = 320, generation = 1L, inFullscreen = false, nowMs = 1_700L)
        assertEquals(SavedFullscreenScroll(8, 2000, 1L), retried.scrollTo)
        plan.recordApplied(actualScrollY = 2000)

        assertNull(plan.check(currentScrollY = 320, generation = 1L, inFullscreen = false, nowMs = 1_900L).scrollTo)
    }

    @Test
    fun reenteringFullscreenWhileAtTopPreservesPendingSavedScrollForSameGeneration() {
        val plan = FullscreenScrollPlan()
        plan.enterFullscreen(x = 16, y = 1500, generation = 2L)
        plan.exitFullscreen(generation = 2L, nowMs = 500L)
        plan.enterFullscreen(x = 0, y = 0, generation = 2L)
        assertEquals(SavedFullscreenScroll(16, 1500, 2L), plan.savedScroll)
        assertEquals(FullscreenScrollPlan.Phase.InFullscreen, plan.currentPhase)

        plan.enterFullscreen(x = 0, y = 0, generation = 3L)
        assertNull(plan.savedScroll)
        assertEquals(FullscreenScrollPlan.Phase.Idle, plan.currentPhase)
    }

    @Test
    fun layoutRearmsAreBoundedByHardForegroundCap() {
        val plan = FullscreenScrollPlan()
        plan.enterFullscreen(x = 0, y = 1400, generation = 1L)
        plan.exitFullscreen(generation = 1L, nowMs = 1_000L)

        val rearm1 = plan.layoutChanged(generation = 1L, nowMs = 1_800L)
        assertTrue(rearm1.observeLayout)
        assertEquals(1_000L, rearm1.scheduleDelays.last())

        val rearm2 = plan.layoutChanged(generation = 1L, nowMs = 2_700L)
        assertTrue(rearm2.observeLayout)
        assertEquals(800L, rearm2.scheduleDelays.last())

        val atCap = plan.check(currentScrollY = 0, generation = 1L, inFullscreen = false, nowMs = 3_500L)
        assertNotNull(atCap.scrollTo)
        assertTrue(atCap.finish)
        assertFalse(plan.observingLayout)
        assertEquals(FullscreenScrollPlan.Phase.Idle, plan.currentPhase)
    }

    private enum class Action {
        Enter,
        Exit,
        PipEnter,
        PipLeave,
        HostStop,
        HostStart,
        Layout,
        CheckZero,
        CheckOther,
        Nav,
        Cancel,
        Tick,
    }

    @Test
    fun exhaustiveStateSpacePreservesAllSafetyAndCleanupInvariants() {
        val actions = Action.entries
        var traces = 0

        fun verify(trace: List<Action>) {
            traces += 1
            val plan = FullscreenScrollPlan()
            var now = 1_000L
            var gen = 1L
            var inFullscreen = false
            var hostInFront = true
            var inPip = false
            var savedGen = -1L
            var cancelled = false
            var restoreOrigin: Long? = null

            fun assertStateInvariants(step: Action) {
                if (!hostInFront || inPip || inFullscreen || cancelled || plan.currentPhase != FullscreenScrollPlan.Phase.Restoring) {
                    assertFalse("trace=$trace step=$step observingLayout leaked", plan.observingLayout)
                }
                if (plan.currentPhase == FullscreenScrollPlan.Phase.Restoring) {
                    assertNotNull("trace=$trace step=$step restoring without saved scroll", plan.savedScroll)
                    assertTrue("trace=$trace step=$step restoring while hidden", hostInFront && !inPip)
                }
            }

            for (action in trace) {
                when (action) {
                    Action.Enter -> {
                        val effect = plan.enterFullscreen(x = 10, y = 1200, generation = gen)
                        assertFalse(effect.observeLayout)
                        inFullscreen = true
                        savedGen = gen
                        cancelled = false
                        restoreOrigin = null
                    }
                    Action.Exit -> {
                        inFullscreen = false
                        val effect = plan.exitFullscreen(generation = gen, nowMs = now)
                        if (effect.observeLayout) {
                            assertTrue(hostInFront && !inPip && savedGen == gen && !cancelled)
                            if (restoreOrigin == null) restoreOrigin = now
                            assertTrue(effect.scheduleDelays.isNotEmpty())
                        }
                    }
                    Action.PipEnter -> {
                        inPip = true
                        val effect = plan.pictureInPictureChanged(floating = true, generation = gen, nowMs = now)
                        assertFalse(effect.observeLayout)
                        restoreOrigin = null
                    }
                    Action.PipLeave -> {
                        inPip = false
                        val effect = plan.pictureInPictureChanged(floating = false, generation = gen, nowMs = now)
                        if (effect.observeLayout) {
                            assertTrue(hostInFront && !inFullscreen && savedGen == gen && !cancelled)
                            if (restoreOrigin == null) restoreOrigin = now
                        }
                    }
                    Action.HostStop -> {
                        hostInFront = false
                        inPip = false
                        val effect = plan.hostStopped()
                        assertFalse(effect.observeLayout)
                        restoreOrigin = null
                    }
                    Action.HostStart -> {
                        hostInFront = true
                        inPip = false
                        val effect = plan.hostStarted(generation = gen, nowMs = now)
                        if (effect.observeLayout) {
                            assertTrue(!inFullscreen && savedGen == gen && !cancelled)
                            restoreOrigin = now
                        }
                    }
                    Action.Layout -> {
                        val effect = plan.layoutChanged(generation = gen, nowMs = now)
                        if (effect.observeLayout) {
                            assertTrue(hostInFront && !inPip && !inFullscreen && savedGen == gen && !cancelled)
                            val started = restoreOrigin!!
                            assertTrue(now < started + FullscreenScrollPlan.MAX_FOREGROUND_RESTORE_MILLIS)
                        }
                    }
                    Action.CheckZero -> {
                        val outcome = plan.check(currentScrollY = 0, generation = gen, inFullscreen = inFullscreen, nowMs = now)
                        if (outcome.scrollTo != null) {
                            assertTrue("trace=$trace restored while hidden", hostInFront && !inPip && !inFullscreen)
                            assertFalse("trace=$trace restored after cancel", cancelled)
                            assertEquals("trace=$trace restored stale generation", gen, outcome.scrollTo.generation)
                            plan.recordApplied(outcome.scrollTo.y)
                        }
                        if (outcome.finish) restoreOrigin = null
                    }
                    Action.CheckOther -> {
                        val outcome = plan.check(currentScrollY = 450, generation = gen, inFullscreen = inFullscreen, nowMs = now)
                        assertNull("trace=$trace overrode non-clamped scroll", outcome.scrollTo)
                        if (outcome.finish) restoreOrigin = null
                    }
                    Action.Nav -> {
                        gen += 1
                    }
                    Action.Cancel -> {
                        val effect = plan.cancel()
                        assertFalse(effect.observeLayout)
                        cancelled = true
                        restoreOrigin = null
                    }
                    Action.Tick -> {
                        now += 600L
                    }
                }
                assertStateInvariants(action)
            }

            if (plan.currentPhase == FullscreenScrollPlan.Phase.Restoring) {
                now += FullscreenScrollPlan.MAX_FOREGROUND_RESTORE_MILLIS + 1L
                val done = plan.check(currentScrollY = 450, generation = gen, inFullscreen = inFullscreen, nowMs = now)
                assertTrue("trace=$trace failed to expire after cap", done.finish)
                assertFalse("trace=$trace layout observer leaked after cap", plan.observingLayout)
            }
        }

        fun explore(depth: Int, trace: ArrayList<Action>) {
            if (depth == 4) {
                verify(trace)
                return
            }
            for (action in actions) {
                trace.add(action)
                explore(depth + 1, trace)
                trace.removeAt(trace.lastIndex)
            }
        }

        explore(0, ArrayList(4))
        assertEquals(12 * 12 * 12 * 12, traces)
    }
}
