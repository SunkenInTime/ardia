package com.ardia.browser

import org.json.JSONObject

class PageMediaPublisher<R : Any>(
    pageId: String,
    private val isPrivate: Boolean,
    private val clock: () -> Long,
    private val wallClock: () -> Double,
    private val timers: (timer: Timer, at: Long?) -> Unit,
    private val post: (reply: R, message: String) -> Boolean,
    private val heardBy: (pageId: String, heard: PageMediaIntake.Heard<*>) -> Unit,
    private val emit: (Map<String, Any?>) -> Unit,
    private val keepsPlaying: () -> Boolean = { false },
    private val documentStarting: () -> Unit = { },
    elapsed: () -> Long = clock,
) {
    enum class Timer { Settle, AskAgain, Event, Departure, Control }

    var pageId: String = pageId
        private set
    private val intake = PageMediaIntake<R>()
    private val control = PageMediaControl(clock, wallClock, post, elapsed)
    private val away = PageMediaAway(intake.frames)
    private val events = PageMediaEvents<Map<String, Any?>>()
    private data class Floating(val frame: String, val element: Int, val scope: Int)

    private var floating: Floating? = null
    private var closingFloating: Floating? = null
    private var lastFloatScope = 0
    private var generation = 0
    private var shownState: Any? = PageMediaState.None.wire

    val currentGeneration: Int get() = generation

    fun heard(data: String?, reply: R, from: Int, fromTop: Boolean = false): Boolean {
        if (data == null || !data.startsWith(PageMediaScript.PREFIX)) return false
        if (from != generation || data.length > PageMediaMessage.LONGEST_MESSAGE + PageMediaScript.PREFIX.length) return true
        deliver(intake.offer(reply, data, clock(), wallClock(), fromTop))
        return true
    }

    fun forget(reply: R) {
        val before = control.revision
        control.forget(reply)
        away.forget(reply)
        timers(Timer.Departure, away.dueAt)
        deliver(intake.forget(reply), before)
    }

    fun fire(timer: Timer) {
        val now = clock()
        when (timer) {
            Timer.Settle -> deliver(intake.settle(now))
            Timer.AskAgain -> {
                for (order in intake.owedOrders(now)) post(order.reply, order.message)
                scheduleIntake()
            }
            Timer.Event -> {
                events.due(now)?.let(::show)
                timers(Timer.Event, events.dueAt)
            }
            Timer.Departure -> run(away.answersDue(now))
            Timer.Control -> { control.expire(); publishControl() }
        }
    }

    val isAway: Boolean get() = away.isAway

    fun leave(departure: Int, keepsPlaying: Boolean, spares: (R) -> Int = { 0 }): Boolean {
        val step = away.leave(departure, keepsPlaying, spares, clock(), clock())
        run(step)
        return step.orders.isNotEmpty()
    }

    fun returned() {
        val controlled = control.dueAt != null
        control.expire()
        if (controlled) publishControl()
        run(away.returned(clock()))
    }

    fun settingChanged(keepsPlaying: Boolean) {
        invalidateControls()
        run(away.settingChanged(keepsPlaying, clock()))
    }

    private fun run(step: PageMediaAway.Step<R>) {
        for (order in step.orders) post(order.reply, order.message)
        for (outcome in step.outcomes) emit(outcomeEvent(outcome))
        timers(Timer.Departure, away.dueAt)
    }

    fun outcomeEvent(outcome: PageMediaAway.Outcome): Map<String, Any?> = mapOf("name" to WEB_VIDEO_EVENT, "outcome" to outcome.wire, "isPrivate" to isPrivate)

    fun transferring() {
        intake.frames.transferring(clock() + TRANSFER_MS)
    }

    fun invalidateControls() {
        if (control.dueAt == null) return
        control.clear()
        publishControl()
    }

    fun floatingCommand(frame: String, element: Int, scope: Int, action: String, seconds: Double?): Boolean {
        val reply = intake.frames.ownerOf(frame) ?: return false
        if (element <= 0 || scope <= 0 || action !in setOf("bind", "unbind", "defer", "close", "play", "pause", "skip")) return false
        val binding = Floating(frame, element, scope)
        if (action == "bind") {
            if (scope <= lastFloatScope && floating != binding) return false
        } else if (action == "close" || action == "unbind") {
            if (floating != binding && closingFloating != binding) return false
        } else if (floating != binding) return false
        val skip = if (action == "skip") PageMediaFrames.skipSeconds(seconds) ?: return false else null
        if (action != "close" && action != "unbind") invalidateControls()
        val body = JSONObject().put("token", frame).put("name", "floating").put("element", element).put("scope", scope).put("action", action)
        if (skip != null) body.put("seconds", skip)
        val sent = post(reply, PageMediaScript.PREFIX + body)
        if (sent && action == "bind") { floating = binding; lastFloatScope = scope }
        if (sent && action == "defer") { closingFloating = binding; floating = null }
        if (sent && action in setOf("unbind", "close")) {
            if (floating == binding) floating = null
            if (closingFloating == binding) closingFloating = null
        }
        return sent
    }

    fun systemCommand(name: String, playback: Int, frame: String, completed: (Boolean) -> Unit): Boolean {
        if (name == "cancelSystem") { control.clearFor(frame, playback); publishControl(); completed(false); return true }
        val best = control.view(intake.frames.frame(frame))?.takeIf { it.report.token == frame && it.report.playback == playback }
        if (!keepsPlaying() || name !in setOf("systemPause", "systemPlay")) { completed(false); return false }
        val sent = control.start(best, name == "systemPlay") { accepted ->
            if (name == "systemPlay" && !accepted) emit(outcomeEvent(PageMediaAway.Outcome.ResumeRefused))
            completed(accepted)
        }
        publishControl()
        return sent
    }

    private fun publishControl() {
        val frame = control.view(intake.frames.best())
        val until = control.holdUntil
        heardBy(pageId, PageMediaIntake.Heard(true, false, frame, resumeUntil = until))
        events.clear()
        timers(Timer.Event, null)
        show(controlPayload(frame))
        timers(Timer.Control, control.dueAt)
    }

    private fun controlPayload(frame: PageMediaFrames.Frame<R>?): Map<String, Any?> = payload(pageId, isPrivate, control.view(frame)) + mapOf("controlSuppressed" to (control.soundSuppressed || control.suppressed(frame)), "resumeUntil" to control.resumeUntil, "controlUntil" to control.holdUntil, "controlPending" to control.playingPending)

    fun command(name: String, seconds: Double?, playback: Int? = null, frame: String? = null, fullscreen: Boolean = false): Boolean {
        invalidateControls()
        val order = intake.frames.order(name, seconds, playback, frame, fullscreen) ?: return false
        intake.answerExpected(clock() + ANSWER_WINDOW_MS)
        return post(order.reply, order.message)
    }

    fun fullscreenCommand(name: String, seconds: Double?): Boolean {
        val frame = intake.frames.best()?.takeIf { it.report.isFullscreen && it.report.hasVideo } ?: return false
        return command(name, seconds, frame.report.playback, frame.report.token, fullscreen = true)
    }

    fun videoClock(): VideoClock? {
        val frame = intake.frames.best()?.takeIf { it.report.isFullscreen && it.report.hasVideo } ?: return null
        val report = frame.report
        if (report.state == PageMediaState.None) return null
        val playing = report.state == PageMediaState.Playing
        val moved = if (playing) (clock() - frame.updatedAt).coerceAtLeast(0) / 1000.0 * report.rate else 0.0
        val duration = report.duration
        val position = (report.position + moved).let { if (duration != null) it.coerceAtMost(duration) else it }
        return VideoClock(position, duration, playing, report.rate, report.inPlayer, report.popOut, report.title, report.aspect)
    }

    fun refresh(): Boolean {
        val order = intake.frames.refreshOrder() ?: return false
        return post(order.reply, order.message)
    }

    fun renamed(newId: String) {
        pageId = newId
        if (shownState != PageMediaState.None.wire || events.dueAt != null) publishControl()
    }

    fun ended() {
        generation += 1
        documentChanged()
    }

    fun documentChanged() {
        floating = null
        closingFloating = null
        lastFloatScope = 0
        control.resetDocument()
        documentStarting()
        away.forget()
        events.clear()
        for (timer in Timer.values()) timers(timer, null)
        val heard = intake.end()
        if (heard.publish) heardBy(pageId, heard)
        if (shownState != PageMediaState.None.wire) show(payload(pageId, isPrivate, null))
    }

    private fun show(event: Map<String, Any?>) {
        emit(event)
        shownState = event["state"]
    }

    private fun deliver(result: PageMediaIntake.Heard<R>?, before: Int = control.revision) {
        scheduleIntake()
        result ?: return
        result.message?.let { message ->
            val owner = intake.frames.ownerOf(message.token)
            if (owner != null) {
                val revision = control.revision
                control.heard(owner, message)
                if (message is PageMediaMessage.ControlAnswer && control.revision != revision) control.receipt?.let(intake.frames::receipt)
            }
            if (owner != null) run(if (message is PageMediaMessage.Answer) away.answered(owner, message) else away.heard(owner, message, keepsPlaying(), clock()))
        }
        if (floating?.let { intake.frames.ownerOf(it.frame) == null } == true) floating = null
        if (closingFloating?.let { intake.frames.ownerOf(it.frame) == null } == true) closingFloating = null
        control.reconcile(intake.frames::owns)
        timers(Timer.Control, control.dueAt)
        val until = control.holdUntil
        if (before != control.revision) { publishControl(); return }
        if (!result.publish && !result.renewed) return
        heardBy(pageId, result.copy(frame = control.view(result.frame), resumeUntil = until))
        if (!result.publish) return
        events.offer(controlPayload(result.frame), clock())?.let(::show)
        timers(Timer.Event, events.dueAt)
    }

    private fun scheduleIntake() {
        timers(Timer.Settle, intake.settleAt)
        timers(Timer.AskAgain, intake.owedAt(clock()))
    }

    companion object {
        const val EVENT = "pages.media"
        const val WEB_VIDEO_EVENT = "pages.webVideo"
        const val ANSWER_WINDOW_MS = 3_000L
        const val TRANSFER_MS = 600L

        fun payload(pageId: String, isPrivate: Boolean, frame: PageMediaFrames.Frame<*>?): Map<String, Any?> {
            val report = frame?.report ?: return mapOf("name" to EVENT, "pageId" to pageId, "state" to PageMediaState.None.wire, "isPrivate" to isPrivate)
            return mapOf(
                "name" to EVENT,
                "pageId" to pageId,
                "state" to report.state.wire,
                "isPrivate" to isPrivate,
                "hasVideo" to report.hasVideo,
                "title" to report.title,
                "artist" to report.artist,
                "artworkUrl" to report.artworkUrl,
                "duration" to report.duration,
                "position" to report.position,
                "rate" to report.rate,
                "at" to frame.updatedWallMs,
                "startedAt" to frame.startedWallMs,
                "canPrevious" to report.canPrevious,
                "canNext" to report.canNext,
                "playback" to report.playback,
                "element" to report.element,
                "frame" to report.token,
                "ended" to report.ended,
                "canPictureInPicture" to false,
                "inPictureInPicture" to false,
                "isFullscreen" to report.isFullscreen,
                "aspect" to report.aspect,
            )
        }
    }
}
