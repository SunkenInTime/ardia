package com.ardia.browser

import android.os.Handler
import android.os.SystemClock
import android.view.View
import android.webkit.WebView

internal data class SavedFullscreenScroll(val x: Int, val y: Int, val generation: Long)

internal class FullscreenScrollPlan(hostInFront: Boolean = true) {
    enum class Phase { Idle, InFullscreen, WaitingForForeground, Restoring }

    data class Effect(
        val checkNow: Boolean = false,
        val cancelTimers: Boolean = false,
        val scheduleDelays: LongArray = EMPTY_DELAYS,
        val observeLayout: Boolean = false,
    ) {
        companion object {
            val None = Effect()
            val Stop = Effect(cancelTimers = true, observeLayout = false)
        }
    }

    data class CheckOutcome(val scrollTo: SavedFullscreenScroll? = null, val finish: Boolean = false)

    private var saved: SavedFullscreenScroll? = null
    private var phase: Phase = Phase.Idle
    private var hostInFront: Boolean = hostInFront
    private var inPictureInPicture: Boolean = false
    private var restoreStartedAt: Long = 0L
    private var windowStartedAt: Long = 0L
    private var clampedY: Int? = null

    val currentPhase: Phase get() = phase
    val savedScroll: SavedFullscreenScroll? get() = saved
    val observingLayout: Boolean get() = phase == Phase.Restoring && hostInFront && !inPictureInPicture

    fun enterFullscreen(x: Int, y: Int, generation: Long): Effect {
        val keep = y <= 1 && saved?.let { it.generation == generation && it.y > 1 } == true
        if (!keep) saved = if (y > 1) SavedFullscreenScroll(x, y, generation) else null
        phase = if (saved != null) Phase.InFullscreen else Phase.Idle
        clampedY = null
        restoreStartedAt = 0L
        windowStartedAt = 0L
        return Effect.Stop
    }

    fun exitFullscreen(generation: Long, nowMs: Long): Effect {
        val current = saved ?: return Effect.None
        if (current.generation != generation) return cancel()
        if (!hostInFront || inPictureInPicture) return deferToForeground()
        return armRestoring(nowMs)
    }

    fun pictureInPictureChanged(floating: Boolean, generation: Long, nowMs: Long): Effect {
        inPictureInPicture = floating
        if (floating) return if (phase == Phase.Restoring) deferToForeground() else Effect.None
        if (!hostInFront || (phase != Phase.WaitingForForeground && phase != Phase.Restoring)) return Effect.None
        val current = saved ?: return cancel()
        return if (current.generation != generation) cancel() else armRestoring(nowMs)
    }

    fun hostStopped(): Effect {
        hostInFront = false
        inPictureInPicture = false
        return if (phase == Phase.Restoring) deferToForeground() else Effect.None
    }

    fun hostStarted(generation: Long, nowMs: Long): Effect {
        hostInFront = true
        inPictureInPicture = false
        if (phase != Phase.WaitingForForeground) return Effect.None
        val current = saved ?: return cancel()
        return if (current.generation != generation) cancel() else armRestoring(nowMs)
    }

    fun layoutChanged(generation: Long, nowMs: Long): Effect {
        if (phase != Phase.Restoring || !hostInFront || inPictureInPicture) return Effect.None
        val current = saved ?: return cancel()
        if (current.generation != generation || nowMs >= deadlineMs()) return cancel()
        return armRestoring(nowMs)
    }

    fun check(currentScrollY: Int, generation: Long, inFullscreen: Boolean, nowMs: Long): CheckOutcome {
        if (phase != Phase.Restoring || !hostInFront || inPictureInPicture) return CheckOutcome()
        val current = saved ?: return CheckOutcome(finish = true)
        if (inFullscreen || current.generation != generation) {
            cancel()
            return CheckOutcome(finish = true)
        }
        val target = if (currentScrollY <= 1 || (clampedY != null && currentScrollY == clampedY)) current else null
        val expired = nowMs >= deadlineMs()
        if (expired) cancel()
        return CheckOutcome(scrollTo = target, finish = expired)
    }

    fun recordApplied(actualScrollY: Int) {
        if (phase != Phase.Restoring) return
        val current = saved ?: return
        clampedY = if (actualScrollY < current.y) actualScrollY else null
    }

    fun cancel(): Effect {
        saved = null
        phase = Phase.Idle
        clampedY = null
        restoreStartedAt = 0L
        windowStartedAt = 0L
        return Effect.Stop
    }

    private fun deferToForeground(): Effect {
        phase = Phase.WaitingForForeground
        clampedY = null
        return Effect.Stop
    }

    private fun armRestoring(nowMs: Long): Effect {
        if (phase != Phase.Restoring) {
            phase = Phase.Restoring
            restoreStartedAt = nowMs
            windowStartedAt = nowMs
            clampedY = null
        } else {
            if (nowMs >= restoreStartedAt + MAX_FOREGROUND_RESTORE_MILLIS) return cancel()
            windowStartedAt = nowMs
        }
        return Effect(checkNow = true, cancelTimers = true, scheduleDelays = remainingDelays(nowMs), observeLayout = true)
    }

    private fun deadlineMs(): Long = minOf(windowStartedAt + RESTORE_WINDOW_MILLIS, restoreStartedAt + MAX_FOREGROUND_RESTORE_MILLIS)

    private fun remainingDelays(nowMs: Long): LongArray {
        val span = (deadlineMs() - nowMs).coerceAtLeast(0L)
        val list = ArrayList<Long>(RESTORE_DELAYS_MILLIS.size + 1)
        for (delay in RESTORE_DELAYS_MILLIS) if (delay <= span) list += delay
        if (span > 0L && (list.isEmpty() || list.last() < span)) list += span
        return list.toLongArray()
    }

    companion object {
        val EMPTY_DELAYS = LongArray(0)
        val RESTORE_DELAYS_MILLIS = longArrayOf(0L, 150L, 350L, 600L, 1_000L)
        const val RESTORE_WINDOW_MILLIS = 1_000L
        const val MAX_FOREGROUND_RESTORE_MILLIS = 2_500L
    }
}

internal class FullscreenScrollRestore(
    private val mainHandler: Handler,
    private val currentWeb: () -> WebView?,
    private val currentGeneration: () -> Long,
    private val isFullscreen: () -> Boolean,
    hostInFront: Boolean = true,
    private val clock: () -> Long = SystemClock::uptimeMillis,
) {
    private val plan = FullscreenScrollPlan(hostInFront)
    private var targetWeb: WebView? = null
    private var layoutWeb: WebView? = null
    private val pending = ArrayList<Runnable>()
    private val layoutListener = View.OnLayoutChangeListener { view, left, top, right, bottom, oldLeft, oldTop, oldRight, oldBottom ->
        if (left == oldLeft && top == oldTop && right == oldRight && bottom == oldBottom) return@OnLayoutChangeListener
        val web = view as? WebView ?: return@OnLayoutChangeListener
        if (web !== currentWeb() || web !== targetWeb) {
            cancel()
            return@OnLayoutChangeListener
        }
        applyEffect(web, plan.layoutChanged(currentGeneration(), clock()))
    }

    fun enterFullscreen() {
        val web = currentWeb() ?: return
        if (targetWeb !== web) cancel()
        val effect = plan.enterFullscreen(web.scrollX, web.scrollY, currentGeneration())
        targetWeb = if (plan.savedScroll != null) web else null
        applyEffect(web, effect)
    }

    fun exitFullscreen() {
        val web = currentWeb() ?: return
        if (web !== targetWeb) {
            cancel()
            return
        }
        applyEffect(web, plan.exitFullscreen(currentGeneration(), clock()))
    }

    fun pictureInPictureChanged(floating: Boolean) {
        val effect = plan.pictureInPictureChanged(floating, currentGeneration(), clock())
        applyIfTracked(effect)
    }

    fun hostStopped() {
        val web = currentWeb()
        val effect = plan.hostStopped()
        if (web != null) applyEffect(web, effect) else clearHooks()
    }

    fun hostStarted() {
        val effect = plan.hostStarted(currentGeneration(), clock())
        applyIfTracked(effect)
    }

    fun cancel() {
        plan.cancel()
        targetWeb = null
        clearHooks()
    }

    private fun applyIfTracked(effect: FullscreenScrollPlan.Effect) {
        val web = currentWeb()
        if (web != null && web === targetWeb) {
            applyEffect(web, effect)
        } else {
            if (plan.savedScroll == null) targetWeb = null
            if (!plan.observingLayout) clearHooks()
        }
    }

    private fun applyEffect(web: WebView, effect: FullscreenScrollPlan.Effect) {
        if (effect.cancelTimers) clearTimers()
        if (plan.savedScroll == null) targetWeb = null
        if (plan.observingLayout) attachLayout(web) else detachLayout()
        if (effect.checkNow && !check(web)) return
        for (delay in effect.scheduleDelays) {
            lateinit var scheduled: Runnable
            scheduled = Runnable {
                pending.remove(scheduled)
                check(web)
            }
            pending += scheduled
            mainHandler.postDelayed(scheduled, delay)
        }
    }

    private fun check(web: WebView): Boolean {
        if (web !== currentWeb() || web !== targetWeb) {
            cancel()
            return false
        }
        val outcome = plan.check(web.scrollY, currentGeneration(), isFullscreen(), clock())
        outcome.scrollTo?.let { target ->
            web.scrollTo(target.x, target.y)
            plan.recordApplied(web.scrollY)
        }
        if (outcome.finish) {
            targetWeb = null
            clearHooks()
            return false
        }
        return true
    }

    private fun attachLayout(web: WebView) {
        if (layoutWeb === web) return
        detachLayout()
        web.addOnLayoutChangeListener(layoutListener)
        layoutWeb = web
    }

    private fun detachLayout() {
        layoutWeb?.removeOnLayoutChangeListener(layoutListener)
        layoutWeb = null
    }

    private fun clearTimers() {
        for (runnable in pending) mainHandler.removeCallbacks(runnable)
        pending.clear()
    }

    private fun clearHooks() {
        clearTimers()
        detachLayout()
    }
}
