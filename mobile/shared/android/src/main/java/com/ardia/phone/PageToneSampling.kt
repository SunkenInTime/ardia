package com.ardia.phone

import com.ardia.browser.PageState
import com.ardia.browser.PageTone
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.withTimeoutOrNull

internal enum class ToneSampleOutcome {
    Sampled,
    Empty,
    Paused,
    Incomplete,
}

internal object PageToneSampling {
    data class Attempt(val tone: PageTone?, val stale: Boolean = false, val paused: Boolean = false)

    suspend fun observe(
        states: Flow<PageState>,
        resamples: Flow<Long>,
        scrolls: Flow<Long>,
        isPaused: () -> Boolean,
        sample: suspend () -> Unit,
    ) {
        val changes = states.map { Triple(it.isLoading, it.scrollDirection, it.isScrolledToTop) }.distinctUntilChanged()
        val scrollTriggers = flow {
            var kept: Long? = null
            scrolls.collect { current ->
                val next = if (isPaused()) kept ?: current else current
                if (next != kept) {
                    kept = next
                    emit(next)
                }
            }
        }
        combine(changes, resamples, scrollTriggers) { state, _, _ -> state.first }.collectLatest { loading ->
            if (loading) return@collectLatest
            sample()
        }
    }

    suspend fun run(
        budgetMillis: Long,
        settleMillis: Long,
        isPaused: () -> Boolean,
        isCurrent: () -> Boolean,
        awaitSettled: suspend () -> Boolean,
        capture: suspend () -> Attempt,
        awaitRetryAfterTouch: suspend () -> Boolean,
        discard: () -> Unit,
        apply: (PageTone?) -> Unit,
    ): ToneSampleOutcome {
        if (isPaused()) {
            discard()
            return ToneSampleOutcome.Paused
        }
        val first = withinBudget(budgetMillis, settleMillis, isPaused, isCurrent, awaitSettled, capture, discard, apply)
        if (first == ToneSampleOutcome.Sampled || first == ToneSampleOutcome.Paused) return first
        discard()
        if (isPaused()) return ToneSampleOutcome.Paused
        if (!isCurrent()) return ToneSampleOutcome.Incomplete
        if (awaitRetryAfterTouch()) {
            if (isPaused()) return ToneSampleOutcome.Paused
            if (!isCurrent()) return ToneSampleOutcome.Incomplete
            val retried = withinBudget(budgetMillis, settleMillis, isPaused, isCurrent, awaitSettled, capture, discard, apply)
            if (retried == ToneSampleOutcome.Empty && isCurrent() && !isPaused()) apply(null)
            return retried
        }
        if (first == ToneSampleOutcome.Empty && isCurrent() && !isPaused()) apply(null)
        return first
    }

    suspend fun withinBudget(
        budgetMillis: Long,
        settleMillis: Long,
        isPaused: () -> Boolean,
        isCurrent: () -> Boolean,
        awaitSettled: suspend () -> Boolean,
        capture: suspend () -> Attempt,
        discard: () -> Unit,
        apply: (PageTone?) -> Unit,
    ): ToneSampleOutcome = withTimeoutOrNull(budgetMillis) {
        delay(settleMillis)
        for (attempt in 0 until 2) {
            if (attempt > 0 && !awaitSettled()) return@withTimeoutOrNull ToneSampleOutcome.Incomplete
            if (!isCurrent()) return@withTimeoutOrNull ToneSampleOutcome.Incomplete
            if (isPaused()) {
                discard()
                return@withTimeoutOrNull ToneSampleOutcome.Paused
            }
            val result = capture()
            when {
                result.paused || isPaused() -> {
                    discard()
                    return@withTimeoutOrNull ToneSampleOutcome.Paused
                }
                result.stale || !isCurrent() -> {
                    discard()
                    if (attempt == 0 && isCurrent()) continue
                    return@withTimeoutOrNull ToneSampleOutcome.Incomplete
                }
                result.tone == null -> {
                    discard()
                    if (attempt == 0) continue
                    return@withTimeoutOrNull ToneSampleOutcome.Empty
                }
                else -> {
                    apply(result.tone)
                    return@withTimeoutOrNull ToneSampleOutcome.Sampled
                }
            }
        }
        ToneSampleOutcome.Incomplete
    } ?: ToneSampleOutcome.Incomplete
}
