package com.ardia.phone

import com.ardia.browser.PageState
import com.ardia.browser.PageTone
import com.ardia.browser.ScrollDirection
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class PageToneSamplingTest {
    private val blue = PageTone(top = 0xFF1010D0.toInt(), bottom = 0xFF1010D0.toInt())

    @Test
    fun withinBudgetReturnsIncompleteOnEarlyUnsettledExit() = runTest {
        var discards = 0
        val applied = ArrayList<PageTone?>()
        val outcome = PageToneSampling.withinBudget(
            budgetMillis = 3_500L,
            settleMillis = 250L,
            isPaused = { false },
            isCurrent = { true },
            awaitSettled = {
                delay(3_000L)
                false
            },
            capture = {
                delay(10L)
                PageToneSampling.Attempt(tone = null)
            },
            discard = { discards += 1 },
            apply = { applied += it },
        )
        assertEquals(ToneSampleOutcome.Incomplete, outcome)
        assertEquals(1, discards)
        assertTrue(applied.isEmpty())
    }

    @Test
    fun anUnsettledSecondAttemptBeforeBudgetTriggersTouchReleaseRecovery() = runTest {
        var captures = 0
        var settleWaits = 0
        var touchWaits = 0
        var discards = 0
        val applied = ArrayList<PageTone?>()
        val outcome = PageToneSampling.run(
            budgetMillis = 3_500L,
            settleMillis = 250L,
            isPaused = { false },
            isCurrent = { true },
            awaitSettled = {
                settleWaits += 1
                delay(3_000L)
                false
            },
            capture = {
                captures += 1
                delay(10L)
                if (captures == 1) PageToneSampling.Attempt(tone = null) else PageToneSampling.Attempt(tone = blue)
            },
            awaitRetryAfterTouch = {
                touchWaits += 1
                delay(500L)
                true
            },
            discard = { discards += 1 },
            apply = { applied += it },
        )
        assertEquals(ToneSampleOutcome.Sampled, outcome)
        assertEquals(1, settleWaits)
        assertEquals(1, touchWaits)
        assertEquals(2, captures)
        assertTrue(discards >= 1)
        assertEquals(listOf<PageTone?>(blue), applied)
    }

    @Test
    fun invalidatedStaleCapturesDoNotCountAsCompletedOrOpenTheGate() = runTest {
        var captures = 0
        var touchWaits = 0
        val applied = ArrayList<PageTone?>()
        val outcome = PageToneSampling.run(
            budgetMillis = 3_500L,
            settleMillis = 250L,
            isPaused = { false },
            isCurrent = { true },
            awaitSettled = { true },
            capture = {
                captures += 1
                PageToneSampling.Attempt(tone = blue, stale = true)
            },
            awaitRetryAfterTouch = {
                touchWaits += 1
                false
            },
            discard = {},
            apply = { applied += it },
        )
        assertEquals(ToneSampleOutcome.Incomplete, outcome)
        assertEquals(2, captures)
        assertEquals(1, touchWaits)
        assertTrue(applied.isEmpty())
    }

    @Test
    fun nullCapturesWhileTouchedRetryAfterReleaseBeforeOpeningTheGate() = runTest {
        var captures = 0
        var touchWaits = 0
        val applied = ArrayList<PageTone?>()
        val outcome = PageToneSampling.run(
            budgetMillis = 3_500L,
            settleMillis = 250L,
            isPaused = { false },
            isCurrent = { true },
            awaitSettled = { true },
            capture = {
                captures += 1
                if (captures <= 2) PageToneSampling.Attempt(tone = null) else PageToneSampling.Attempt(tone = blue)
            },
            awaitRetryAfterTouch = {
                touchWaits += 1
                true
            },
            discard = {},
            apply = { applied += it },
        )
        assertEquals(ToneSampleOutcome.Sampled, outcome)
        assertEquals(3, captures)
        assertEquals(1, touchWaits)
        assertEquals(listOf<PageTone?>(blue), applied)
    }

    @Test
    fun aSettledEmptyPageWithNoTouchOpensTheToneGateOnce() = runTest {
        var captures = 0
        var touchWaits = 0
        val applied = ArrayList<PageTone?>()
        val outcome = PageToneSampling.run(
            budgetMillis = 3_500L,
            settleMillis = 250L,
            isPaused = { false },
            isCurrent = { true },
            awaitSettled = { true },
            capture = {
                captures += 1
                PageToneSampling.Attempt(tone = null)
            },
            awaitRetryAfterTouch = {
                touchWaits += 1
                false
            },
            discard = {},
            apply = { applied += it },
        )
        assertEquals(ToneSampleOutcome.Empty, outcome)
        assertEquals(2, captures)
        assertEquals(1, touchWaits)
        assertEquals(listOf<PageTone?>(null), applied)
    }

    @Test
    fun pausingDuringCaptureStopsWithoutTouchRecovery() = runTest {
        var paused = false
        var touchWaits = 0
        var discards = 0
        val applied = ArrayList<PageTone?>()
        val outcome = PageToneSampling.run(
            budgetMillis = 3_500L,
            settleMillis = 250L,
            isPaused = { paused },
            isCurrent = { true },
            awaitSettled = { true },
            capture = {
                paused = true
                PageToneSampling.Attempt(tone = blue, paused = true)
            },
            awaitRetryAfterTouch = {
                touchWaits += 1
                true
            },
            discard = { discards += 1 },
            apply = { applied += it },
        )
        assertEquals(ToneSampleOutcome.Paused, outcome)
        assertEquals(0, touchWaits)
        assertEquals(1, discards)
        assertTrue(applied.isEmpty())
    }

    @Test
    fun aViewOrDocumentChangeBeforeRetrySkipsTouchRecovery() = runTest {
        var current = true
        var touchWaits = 0
        val applied = ArrayList<PageTone?>()
        val outcome = PageToneSampling.run(
            budgetMillis = 3_500L,
            settleMillis = 250L,
            isPaused = { false },
            isCurrent = { current },
            awaitSettled = {
                current = false
                false
            },
            capture = { PageToneSampling.Attempt(tone = null) },
            awaitRetryAfterTouch = {
                touchWaits += 1
                true
            },
            discard = {},
            apply = { applied += it },
        )
        assertEquals(ToneSampleOutcome.Incomplete, outcome)
        assertEquals(0, touchWaits)
        assertTrue(applied.isEmpty())
    }

    @Test
    fun outerBudgetTimeoutTriggersTouchReleaseRecovery() = runTest {
        var captures = 0
        var touchWaits = 0
        var discards = 0
        val applied = ArrayList<PageTone?>()
        val outcome = PageToneSampling.run(
            budgetMillis = 3_500L,
            settleMillis = 250L,
            isPaused = { false },
            isCurrent = { true },
            awaitSettled = { true },
            capture = {
                captures += 1
                if (captures == 1) {
                    delay(4_000L)
                    PageToneSampling.Attempt(tone = null)
                } else {
                    PageToneSampling.Attempt(tone = blue)
                }
            },
            awaitRetryAfterTouch = {
                touchWaits += 1
                true
            },
            discard = { discards += 1 },
            apply = { applied += it },
        )
        assertEquals(ToneSampleOutcome.Sampled, outcome)
        assertEquals(2, captures)
        assertEquals(1, touchWaits)
        assertEquals(1, discards)
        assertEquals(listOf<PageTone?>(blue), applied)
    }

    @OptIn(ExperimentalCoroutinesApi::class)
    @Test
    fun oneWayScrollingResamplesAfterEachScrollSettles() = runTest {
        val states = MutableStateFlow(PageState(isLoading = false, scrollDirection = ScrollDirection.Down, isScrolledToTop = false))
        val resamples = MutableStateFlow(0L)
        val scrolls = MutableStateFlow(0L)
        val red = PageTone(top = 0xFFE53935.toInt(), bottom = 0xFFE53935.toInt())
        val green = PageTone(top = 0xFF43A047.toInt(), bottom = 0xFF43A047.toInt())
        val toneAtBand = arrayOf(red, green, blue)
        var band = 0
        var captures = 0
        val applied = ArrayList<PageTone?>()
        val job = launch {
            PageToneSampling.observe(states, resamples, scrolls, isPaused = { false }) {
                PageToneSampling.run(
                    budgetMillis = 3_500L,
                    settleMillis = 250L,
                    isPaused = { false },
                    isCurrent = { true },
                    awaitSettled = { true },
                    capture = {
                        captures += 1
                        PageToneSampling.Attempt(tone = toneAtBand[band])
                    },
                    awaitRetryAfterTouch = { false },
                    discard = {},
                    apply = { applied += it },
                )
            }
        }
        advanceTimeBy(300L)
        runCurrent()
        assertEquals(1, captures)
        assertEquals(listOf<PageTone?>(red), applied)

        band = 1
        repeat(5) {
            scrolls.value += 1
            advanceTimeBy(50L)
            runCurrent()
        }
        assertEquals(1, captures)

        advanceTimeBy(250L)
        runCurrent()
        assertEquals(2, captures)
        assertEquals(listOf<PageTone?>(red, green), applied)

        band = 2
        scrolls.value += 1
        advanceTimeBy(300L)
        runCurrent()
        assertEquals(3, captures)
        assertEquals(listOf<PageTone?>(red, green, blue), applied)
        job.cancel()
    }

    @OptIn(ExperimentalCoroutinesApi::class)
    @Test
    fun scrollingWhilePausedDoesNotSpamDiscardsAndResamplesWhenUnpaused() = runTest {
        val states = MutableStateFlow(PageState(isLoading = false, scrollDirection = ScrollDirection.Down, isScrolledToTop = false))
        val resamples = MutableStateFlow(0L)
        val scrolls = MutableStateFlow(0L)
        var paused = false
        var discards = 0
        var captures = 0
        val job = launch {
            PageToneSampling.observe(states, resamples, scrolls, isPaused = { paused }) {
                PageToneSampling.run(
                    budgetMillis = 3_500L,
                    settleMillis = 250L,
                    isPaused = { paused },
                    isCurrent = { true },
                    awaitSettled = { true },
                    capture = {
                        captures += 1
                        PageToneSampling.Attempt(tone = blue)
                    },
                    awaitRetryAfterTouch = { false },
                    discard = { discards += 1 },
                    apply = {},
                )
            }
        }
        advanceTimeBy(300L)
        runCurrent()
        assertEquals(1, captures)
        assertEquals(0, discards)

        paused = true
        resamples.value += 1
        runCurrent()
        assertEquals(1, discards)

        repeat(5) {
            scrolls.value += 1
            advanceTimeBy(300L)
            runCurrent()
        }
        assertEquals(1, discards)
        assertEquals(1, captures)

        paused = false
        resamples.value += 1
        advanceTimeBy(300L)
        runCurrent()
        assertEquals(2, captures)
        job.cancel()
    }
}
