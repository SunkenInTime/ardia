package com.ardia.browser

import org.json.JSONObject

class PageMediaFrames<R : Any>(private val isTop: (R) -> Boolean = { false }) {
    class Frame<R>(
        val report: PageMediaReport,
        val reply: R,
        val updatedAt: Long,
        val updatedWallMs: Double,
        val startedAt: Long,
        val startedWallMs: Double,
        val pausedAt: Long?,
    )

    data class Order<R>(val reply: R, val message: String)

    private class Held(val report: PageMediaReport, val at: Long, val wallMs: Double)

    private class Continuing(val token: String, val playback: Int, val startedAt: Long, val startedWallMs: Double, val until: Long)

    private val frames = LinkedHashMap<R, Frame<R>>()
    private val known = LinkedHashMap<R, String>()
    private val held = LinkedHashMap<R, Held>()
    private val continuing = LinkedHashMap<R, Continuing>()
    private var transferUntil = Long.MIN_VALUE

    val reporting: Int get() = frames.size

    val nextSettle: Long? get() = if (held.isEmpty()) null else transferUntil

    fun transferring(until: Long) {
        transferUntil = maxOf(transferUntil, until)
        for ((owner, frame) in frames) {
            if (frame.report.state != PageMediaState.Playing) continue
            continuing[owner] = Continuing(frame.report.token, frame.report.playback, frame.startedAt, frame.startedWallMs, transferUntil)
        }
    }

    fun heard(message: PageMediaMessage, owner: R, now: Long, wallMs: Double) {
        if (known.any { it.key != owner && it.value == message.token }) return
        when (message) {
            is PageMediaMessage.Hello -> remember(owner, message.token)
            is PageMediaMessage.Gone -> if (known[owner] == message.token) forget(owner)
            is PageMediaMessage.Report -> {
                remember(owner, message.report.token)
                take(owner, message.report, now, wallMs)
            }
            is PageMediaMessage.Left, is PageMediaMessage.Undone, is PageMediaMessage.Answer, is PageMediaMessage.ControlAnswer, is PageMediaMessage.ControlGone -> Unit
        }
    }

    fun owns(owner: R, token: String): Boolean = known[owner] == token

    fun ownerOf(token: String): R? = known.entries.firstOrNull { it.value == token }?.key

    val knownFrames: List<Pair<R, String>> get() = known.entries.map { it.key to it.value }

    val playingFrames: List<Pair<R, String>> get() = frames.values.filter { it.report.state == PageMediaState.Playing }.map { it.reply to it.report.token }

    fun settle(now: Long): Boolean {
        if (now >= transferUntil) continuing.entries.removeAll { it.value.until <= now }
        if (held.isEmpty() || now < transferUntil) return false
        val due = held.toList()
        held.clear()
        for ((owner, pause) in due) store(owner, pause.report, pause.at, pause.wallMs)
        return true
    }

    fun holds(owner: R): Boolean = owner in frames

    fun drop(owner: R) = forget(owner)

    private fun remember(owner: R, token: String) {
        if (known[owner] != token) {
            frames.remove(owner)
            held.remove(owner)
        }
        known.remove(owner)
        known[owner] = token
        while (known.size > KNOWN_FRAMES) forget(leastNeeded(owner))
    }

    private fun leastNeeded(keeping: R): R {
        val others = known.keys.filter { it != keeping && !isTop(it) }
        return others.firstOrNull { it !in frames }
            ?: others.firstOrNull { frames[it]?.report?.state != PageMediaState.Playing }
            ?: others.first()
    }

    internal fun forget(owner: R) {
        continuing.remove(owner)
        known.remove(owner)
        frames.remove(owner)
        held.remove(owner)
    }

    private fun take(owner: R, report: PageMediaReport, now: Long, wallMs: Double) {
        val previous = frames[owner]
        if (report.state == PageMediaState.None) {
            frames.remove(owner)
            held.remove(owner)
            return
        }
        if (now < transferUntil && report.state == PageMediaState.Paused && previous?.report?.state == PageMediaState.Playing) {
            held[owner] = Held(report, now, wallMs)
            return
        }
        store(owner, report, now, wallMs)
    }

    private fun store(owner: R, report: PageMediaReport, now: Long, wallMs: Double) {
        val previous = frames[owner]
        held.remove(owner)
        val carried = continuing[owner]?.takeIf { report.state == PageMediaState.Playing && now < it.until && it.token == report.token && it.playback == report.playback }
        val started = report.state == PageMediaState.Playing && carried == null && (previous?.let { it.report.plays < report.plays || (report.playback > 0 && it.report.playback != report.playback) } ?: true)
        val pausedAt = if (report.state == PageMediaState.Playing) null else (previous?.takeIf { it.report.state == report.state }?.pausedAt ?: now)
        frames.remove(owner)
        frames[owner] = Frame(
            report = report,
            reply = owner,
            updatedAt = now,
            updatedWallMs = wallMs,
            startedAt = carried?.startedAt ?: if (started) now else previous?.startedAt ?: now,
            startedWallMs = carried?.startedWallMs ?: if (started) wallMs else previous?.startedWallMs ?: wallMs,
            pausedAt = pausedAt,
        )
        while (frames.size > REPORTING_FRAMES) {
            val others = frames.entries.filter { it.key != owner && !isTop(it.key) }
            val idle = others.firstOrNull { it.value.report.state != PageMediaState.Playing } ?: others.first()
            frames.remove(idle.key)
            held.remove(idle.key)
        }
    }

    fun frame(token: String): Frame<R>? = frames.values.firstOrNull { it.report.token == token }

    fun receipt(frame: Frame<R>) {
        if (owns(frame.reply, frame.report.token)) store(frame.reply, frame.report, frame.updatedAt, frame.updatedWallMs)
    }

    fun best(): Frame<R>? = frames.values.maxWithOrNull(
        compareBy<Frame<R>> { it.report.isFullscreen && it.report.hasVideo }
            .thenBy { it.report.state == PageMediaState.Playing }
            .thenBy { if (it.report.state == PageMediaState.Playing) it.startedAt else it.updatedAt }
            .thenBy { isTop(it.reply) },
    )

    fun order(command: String, seconds: Double?, playback: Int? = null, token: String? = null, fullscreen: Boolean = false): Order<R>? {
        val frame = (if (token.isNullOrEmpty()) best() else frames.values.firstOrNull { it.report.token == token }) ?: return null
        val report = frame.report
        val accepted = when (command) {
            "play", "pause" -> true
            "skip" -> skipSeconds(seconds) != null
            "seek" -> seekSecond(seconds) != null
            "rate" -> rateHundredths(seconds) != null
            "previous" -> report.canPrevious
            "next" -> report.canNext
            else -> false
        }
        if (!accepted) return null
        val sentSeconds = when (command) {
            "skip" -> skipSeconds(seconds)
            "seek" -> seekSecond(seconds)
            "rate" -> rateHundredths(seconds)
            else -> null
        }
        return order(frame.reply, frame.report.token, if (fullscreen) "fullscreen:$command" else command, sentSeconds, stamp = playback?.takeIf { it > 0 })
    }

    fun refreshOrder(): Order<R>? = best()?.let { build(it, REFRESH_COMMAND, null) }

    fun refreshOrder(owner: R): Order<R>? = frames[owner]?.let { build(it, REFRESH_COMMAND, null) }

    fun leaveOrder(owner: R, token: String, departure: Int, clock: Long): Order<R> = order(owner, token, LEAVE_COMMAND, stamp = departure, clock = clock)

    fun departOrder(owner: R, token: String, generation: Int, spares: Int, asked: Int, clock: Long): Order<R> =
        order(owner, token, DEPART_COMMAND, seconds = spares, stamp = generation, clock = clock, asked = asked)

    fun returnedOrder(owner: R, token: String, undo: Int, clock: Long): Order<R> = order(owner, token, RETURNED_COMMAND, stamp = undo, clock = clock)

    fun keepPlayingOrder(owner: R, token: String, keepsPlaying: Boolean, clock: Long): Order<R> =
        order(owner, token, KEEP_PLAYING_COMMAND, seconds = if (keepsPlaying) 1 else 0, clock = clock)

    fun syncOrder(owner: R, token: String, clock: Long): Order<R> = order(owner, token, SYNC_COMMAND, clock = clock)

    private fun build(frame: Frame<R>, command: String, seconds: Int?): Order<R> = order(frame.reply, frame.report.token, command, seconds)

    fun clear() {
        frames.clear()
        known.clear()
        held.clear()
        continuing.clear()
        transferUntil = Long.MIN_VALUE
    }

    companion object {
        fun <R> order(reply: R, token: String, command: String, seconds: Int? = null, stamp: Int? = null, clock: Long? = null, asked: Int? = null): Order<R> {
            val body = JSONObject().put("token", token).put("name", command)
            if (seconds != null) body.put("seconds", seconds)
            if (stamp != null) body.put("stamp", stamp)
            if (clock != null) body.put("clock", clock)
            if (asked != null) body.put("answer", asked)
            return Order(reply, PageMediaScript.PREFIX + body)
        }

        const val LEAVE_COMMAND = "leave"
        const val DEPART_COMMAND = "depart"
        const val RETURNED_COMMAND = "returned"
        const val KEEP_PLAYING_COMMAND = "keepPlaying"
        const val SYNC_COMMAND = "sync"

        const val REPORTING_FRAMES = 8
        const val KNOWN_FRAMES = 16
        const val REFRESH_COMMAND = "report"
        val SKIP_CHOICES = listOf(10, 15, 30)

        fun seekSecond(value: Double?): Int? {
            value ?: return null
            if (!value.isFinite() || value < 0 || value > PageMediaMessage.LONGEST_DURATION) return null
            return kotlin.math.round(value).toInt()
        }

        fun rateHundredths(value: Double?): Int? {
            value ?: return null
            if (!value.isFinite() || value < SLOWEST_RATE || value > FASTEST_RATE) return null
            return kotlin.math.round(value * 100).toInt()
        }

        const val SLOWEST_RATE = 0.25
        const val FASTEST_RATE = 4.0

        fun skipSeconds(value: Double?): Int? {
            value ?: return null
            if (!value.isFinite()) return null
            val choice = SKIP_CHOICES.firstOrNull { it.toDouble() == kotlin.math.abs(value) } ?: return null
            return if (value < 0) -choice else choice
        }
    }
}
