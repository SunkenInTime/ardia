package com.ardia.android.ui

import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.hapticfeedback.HapticFeedback
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChange
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.Dp
import com.ardia.android.browse.Browser

internal object DeckPullPhysics {
    const val OPENS_AT_DP = 36f
    private const val TRAVEL_SHARE = 0.34f

    fun opens(travelDp: Float): Boolean = travelDp > OPENS_AT_DP

    fun progress(travelPx: Float, heightPx: Float, from: Float): Float =
        if (heightPx > 0f && travelPx.isFinite()) (from + travelPx / (heightPx * TRAVEL_SHARE)).coerceIn(0f, 1f) else from
}

@Stable
internal class DeckPull(
    private val transition: DeckTransitionController,
    private val density: Float,
    private val haptics: HapticFeedback,
    private val preparePicture: (() -> Unit) -> Unit,
    private val openDeck: () -> Unit,
) {
    private var gesture = 0
    private var pulling = false
    private var travel = 0f
    private var armed = false
    private var caughtAt = 0f

    fun begin() {
        cancel()
        val mine = ++gesture
        pulling = true
        travel = 0f
        armed = false
        caughtAt = if (transition.isReturning) transition.currentProgress().coerceIn(0f, 1f) else 0f
        transition.pullTo(0f, caughtAt)
        if (transition.isReturning) return transition.beginPull()
        val tab = transition.placeOfPulledPage()?.tab?.id ?: return
        preparePicture {
            if (pulling && gesture == mine && transition.placeOfPulledPage()?.tab?.id == tab) transition.beginPull()
        }
    }

    fun by(up: Float) {
        if (!pulling) return
        travel += up
        transition.pullTo(travel, caughtAt)
        val opens = DeckPullPhysics.opens(travel / density)
        if (opens == armed) return
        armed = opens
        haptics.performHapticFeedback(if (opens) HapticFeedbackType.GestureThresholdActivate else HapticFeedbackType.SegmentFrequentTick)
    }

    fun end() {
        if (!pulling) return
        pulling = false
        if (armed) openDeck() else transition.endPull()
    }

    fun cancel() {
        if (!pulling) return
        pulling = false
        transition.endPull()
    }
}

internal fun Modifier.outOfReachWhilePulled(transition: DeckTransitionController): Modifier =
    if (transition.isPulled) {
        clearAndSetSemantics {}.focusProperties { onEnter = { cancelFocusChange() } }.focusGroup()
    } else {
        this
    }

internal fun Modifier.catchesReturningPage(transition: DeckTransitionController, pull: DeckPull, barHeight: Dp): Modifier =
    pointerInput(transition, pull, barHeight) {
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false)
            down.consume()
            val catches = transition.isReturning && down.position.y >= size.height - barHeight.toPx()
            if (catches) pull.begin()
            try {
                while (true) {
                    val changes = awaitPointerEvent().changes
                    val change = changes.firstOrNull { it.id == down.id }
                    val up = -(change?.positionChange()?.y ?: 0f)
                    val taken = change == null || change.isConsumed
                    changes.forEach { it.consume() }
                    if (taken) break
                    if (catches) pull.by(up)
                    if (change?.pressed == false) {
                        if (catches) pull.end()
                        break
                    }
                }
            } finally {
                if (catches) pull.cancel()
            }
        }
    }

@Composable
internal fun rememberDeckPull(browser: Browser, transition: DeckTransitionController): DeckPull {
    val density = LocalDensity.current.density
    val haptics = LocalHapticFeedback.current
    return remember(browser, transition, density, haptics) {
        DeckPull(transition, density, haptics, browser::pictureShownPage, browser::showDeck)
    }
}
