package com.ardia.browser

import org.json.JSONObject

internal class PageMediaControl<R : Any>(
    private val clock: () -> Long,
    private val wallClock: () -> Double,
    private val post: (R, String) -> Boolean,
    private val elapsed: () -> Long = clock,
) {
    private sealed class State<R : Any>(val frame: PageMediaFrames.Frame<R>, val request: Int, val until: Long)
    private class Asked<R : Any>(frame: PageMediaFrames.Frame<R>, request: Int, val play: Boolean, until: Long, val completed: (Boolean) -> Unit) : State<R>(frame, request, until) {
        var proposed: PageMediaFrames.Frame<R>? = null
    }
    private class Offer<R : Any>(frame: PageMediaFrames.Frame<R>, request: Int, until: Long) : State<R>(frame, request, until)
    private class Warm<R : Any>(frame: PageMediaFrames.Frame<R>, request: Int, until: Long) : State<R>(frame, request, until)
    private data class Owner<R>(val reply: R, val token: String)

    private var sequence = 0
    private var state: State<R>? = null
    private val retired = HashMap<Owner<R>, Int>()
    private val confirmed = HashMap<Owner<R>, Int>()
    private val latest = HashMap<Owner<R>, Int>()
    private var quarantined = false

    val soundSuppressed: Boolean get() = quarantined || playingPending
    var revision = 0
        private set

    val dueAt: Long? get() = state?.until?.let { clock() + (it - elapsed()).coerceAtLeast(0) }
    val playingPending: Boolean get() = (state as? Asked)?.play == true
    val receipt: PageMediaFrames.Frame<R>? get() = state?.takeIf { it is Offer || it is Warm }?.frame

    fun view(best: PageMediaFrames.Frame<R>?): PageMediaFrames.Frame<R>? = state?.let {
        if (it is Asked && !it.play) best else it.frame
    } ?: best?.let { if (suppressed(it)) it.with(it.report.copy(state = PageMediaState.Paused)) else it }

    fun suppressed(frame: PageMediaFrames.Frame<R>?): Boolean {
        frame ?: return false
        val owner = Owner(frame.reply, frame.report.token)
        if (confirmed[owner] == frame.report.playback) return false
        return frame.report.systemPlay > 0 || retired[owner]?.let { frame.report.playback <= it } == true
    }

    val holdUntil: Long? get() = state?.takeIf { (it !is Asked || it.play) && elapsed() < it.until }?.let { clock() + it.until - elapsed() }
    val resumeUntil: Long? get() = (state as? Offer)?.takeIf { elapsed() < it.until }?.let { clock() + it.until - elapsed() }

    fun start(frame: PageMediaFrames.Frame<R>?, play: Boolean, completed: (Boolean) -> Unit): Boolean {
        expire()
        val offered = state as? Offer
        val selected = if (play) offered?.frame?.takeIf { same(it, frame) } else frame
        if (selected == null || selected.report.playback == 0 || (!play && selected.report.state != PageMediaState.Playing)) {
            if (offered != null && same(offered.frame, frame)) clear()
            completed(false)
            return false
        }
        if (play) state = null else clear()
        sequence = if (sequence >= Int.MAX_VALUE - 1) 1 else sequence + 1
        val asked = Asked(selected, sequence, play, elapsed() + COMMAND_MILLIS, completed)
        state = asked
        if (play) quarantined = true
        revision++
        if (!send(asked, if (play) "systemPlay" else "systemPause", wallClock().toLong() + COMMAND_MILLIS)) {
            clear()
            return false
        }
        return true
    }

    fun heard(reply: R, message: PageMediaMessage) {
        expire()
        when (message) {
            is PageMediaMessage.Report -> {
                val report = message.report
                val frame = PageMediaFrames.Frame(report, reply, clock(), wallClock(), clock(), wallClock(), null)
                val owner = Owner(reply, report.token)
                val newer = report.playback > (latest[owner] ?: 0)
                latest[owner] = maxOf(latest[owner] ?: 0, report.playback)
                if (report.systemPlay > 0) retire(frame)
                val active = state
                if ((active is Offer || active is Asked && !active.play) && active.request == message.revokedPause && active.frame.reply == reply && active.frame.report.token == report.token) clear(sendCancellation = false)
                if (active is Warm && ((same(active.frame, frame) && report.state != PageMediaState.Playing) || (active.frame.reply == reply && active.frame.report.token == report.token && report.state == PageMediaState.None))) clear()
                if (report.state == PageMediaState.Playing && report.systemPlay == 0 && newer && !suppressed(frame)) {
                    clear()
                    confirmed.remove(owner)
                    if (quarantined) { quarantined = false; revision++ }
                }
            }
            is PageMediaMessage.ControlGone -> {
                val active = state
                if (active != null && matches(active, reply, message.token, message.request, message.playback)) clear(sendCancellation = false)
            }
            is PageMediaMessage.ControlAnswer -> {
                val active = state as? Asked ?: return
                if (!matches(active, reply, message.token, message.request, message.playback)) return
                val report = message.receipt
                if (!message.accepted || report == null || report.ended || report.playback <= 0) { clear(); return }
                val receipt = active.frame.with(report)
                if (!active.play) {
                    if (message.confirmed || report.state != PageMediaState.Paused || report.playback != active.frame.report.playback || report.systemPause != active.request) { clear(); return }
                    state = Offer(receipt, active.request, active.until - COMMAND_MILLIS + PAUSE_MILLIS)
                    revision++
                    active.completed(true)
                } else if (!message.confirmed) {
                    if (report.state != PageMediaState.Playing || report.playback == active.frame.report.playback) { clear(); return }
                    retire(receipt)
                    active.proposed = receipt
                    revision++
                    if (!send(active, "confirmSystem")) clear()
                } else {
                    val proposed = active.proposed ?: return
                    if (report.state != PageMediaState.Playing || report.playback != proposed.report.playback) { clear(); return }
                    confirmed[Owner(reply, message.token)] = report.playback
                    quarantined = false
                    state = Warm(receipt, active.request, active.until)
                    revision++
                    active.completed(true)
                }
            }
            else -> Unit
        }
    }

    fun reconcile(owns: (R, String) -> Boolean) {
        if (state?.let { !owns(it.frame.reply, it.frame.report.token) } == true) clear()
        for (records in listOf(retired, confirmed, latest)) records.keys.removeAll { !owns(it.reply, it.token) }
    }

    fun forget(reply: R) {
        if (state?.frame?.reply == reply) clear()
        retired.keys.removeAll { it.reply == reply }
        confirmed.keys.removeAll { it.reply == reply }
        latest.keys.removeAll { it.reply == reply }
    }

    fun expire() {
        if (state?.let { elapsed() >= it.until } == true) clear()
    }

    fun clearFor(token: String, playback: Int) {
        if (state?.let { it.frame.report.token == token && it.frame.report.playback == playback } == true) clear()
    }

    fun resetDocument() {
        clear()
        retired.clear()
        confirmed.clear()
        latest.clear()
        quarantined = false
    }

    fun clear(sendCancellation: Boolean = true) {
        val active = state ?: return
        state = null
        revision++
        if (active is Asked) active.proposed?.let(::retire)
        if (sendCancellation && active !is Warm) send(active, "cancelSystem")
        if (active is Asked) active.completed(false)
    }

    private fun retire(frame: PageMediaFrames.Frame<R>) {
        val owner = Owner(frame.reply, frame.report.token)
        val prior = retired[owner] ?: 0
        latest[owner] = maxOf(latest[owner] ?: 0, frame.report.playback)
        if (frame.report.playback > prior) { retired[owner] = frame.report.playback; revision++ }
    }

    private fun send(active: State<R>, name: String, deadline: Long? = null): Boolean {
        val body = JSONObject().put("token", active.frame.report.token).put("name", name).put("request", active.request).put("stamp", active.frame.report.playback)
        if (deadline != null) body.put("deadline", deadline)
        return post(active.frame.reply, PageMediaScript.PREFIX + body)
    }

    private fun same(first: PageMediaFrames.Frame<R>, second: PageMediaFrames.Frame<R>?): Boolean = second != null && first.reply == second.reply && first.report.token == second.report.token && first.report.playback == second.report.playback
    private fun matches(active: State<R>, reply: R, token: String, request: Int, playback: Int): Boolean = active.frame.reply == reply && active.frame.report.token == token && active.request == request && active.frame.report.playback == playback
    private fun PageMediaFrames.Frame<R>.with(report: PageMediaReport): PageMediaFrames.Frame<R> {
        val started = report.state == PageMediaState.Playing && report.playback != this.report.playback
        return PageMediaFrames.Frame(report, reply, clock(), wallClock(), if (started) clock() else startedAt, if (started) wallClock() else startedWallMs, if (report.state == PageMediaState.Paused) clock() else null)
    }

    companion object {
        const val COMMAND_MILLIS = 3_000L
        const val PAUSE_MILLIS = 600_000L
    }
}
