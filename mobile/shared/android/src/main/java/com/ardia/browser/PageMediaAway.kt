package com.ardia.browser

class PageMediaAway<R : Any>(private val frames: PageMediaFrames<R>) {
    enum class Outcome(val wire: String) {
        ResumeRefused("resumeRefused"),
        PausedOnLeaving("pausedOnLeaving"),
        AnswerLate("answerLate"),
        DepartureUndone("departureUndone"),
        DepartureUndoRefused("departureUndoRefused"),
    }

    data class Step<R>(val orders: List<PageMediaFrames.Order<R>> = emptyList(), val outcomes: List<Outcome> = emptyList())

    private class Asked(val owner: Any, val token: String)

    private var away = false
    private var departure = 0
    private val asked = LinkedHashMap<Int, Asked>()
    private val unconfirmed = LinkedHashSet<Pair<R, String>>()
    private val leftAsked = HashSet<Pair<Any, String>>()
    private val undoAsked = HashMap<Pair<Any, String>, Int>()
    private val counted = HashSet<Outcome>()
    private var answersDueAt: Long? = null
    private var nextAsk = 0

    val dueAt: Long? get() = answersDueAt

    val isAway: Boolean get() = away

    fun leave(generation: Int, keepsPlaying: Boolean, spares: (R) -> Int, now: Long, clock: Long): Step<R> {
        away = true
        departure = generation
        asked.clear()
        unconfirmed.clear()
        leftAsked.clear()
        undoAsked.clear()
        counted.clear()
        answersDueAt = null
        if (keepsPlaying) {
            val playing = frames.playingFrames
            leftAsked += playing.map { (owner, token) -> owner to token }
            return Step(playing.map { (owner, token) -> frames.leaveOrder(owner, token, generation, clock) })
        }
        val orders = frames.knownFrames.map { (owner, token) ->
            nextAsk = if (nextAsk >= Int.MAX_VALUE - 1) 1 else nextAsk + 1
            asked[nextAsk] = Asked(owner, token)
            unconfirmed += owner to token
            frames.departOrder(owner, token, generation, spares(owner), nextAsk, clock)
        }
        if (orders.isNotEmpty()) answersDueAt = now + ANSWER_LIMIT_MS
        return Step(orders)
    }

    fun answered(owner: R, answer: PageMediaMessage.Answer): Step<R> {
        val pending = asked[answer.asked] ?: return Step()
        if (pending.owner != owner || pending.token != answer.token) return Step()
        asked.remove(answer.asked)
        if (!away) return Step()
        unconfirmed -= owner to answer.token
        if (asked.isEmpty()) answersDueAt = null
        return if (answer.value > 0) once(Outcome.PausedOnLeaving) else Step()
    }

    fun answersDue(now: Long): Step<R> {
        val due = answersDueAt ?: return Step()
        if (now < due) return Step()
        answersDueAt = null
        val overdue = asked.isNotEmpty()
        asked.clear()
        if (!away || !overdue) return Step()
        return once(Outcome.AnswerLate)
    }

    fun returned(clock: Long): Step<R> {
        if (!away) return Step()
        away = false
        asked.clear()
        leftAsked.clear()
        answersDueAt = null
        val undo = unconfirmed.toList()
        unconfirmed.clear()
        for ((owner, token) in undo) undoAsked[owner to token] = departure
        val reporting = frames.knownFrames.filter { it !in undo }
        val orders = reporting.map { (owner, token) -> frames.returnedOrder(owner, token, 0, clock) } +
            undo.map { (owner, token) -> frames.returnedOrder(owner, token, departure, clock) }
        return Step(orders)
    }

    fun heard(owner: R, message: PageMediaMessage, keepsPlaying: Boolean, clock: Long): Step<R> = when (message) {
        is PageMediaMessage.Left -> left(owner, message)
        is PageMediaMessage.Undone -> undone(owner, message)
        is PageMediaMessage.Hello -> Step(listOf(frames.syncOrder(owner, message.token, clock)) + catchUp(owner, message.token, message.keepsPlaying, keepsPlaying, clock))
        is PageMediaMessage.Report -> Step(catchUp(owner, message.token, message.keepsPlaying, keepsPlaying, clock))
        else -> Step()
    }

    fun settingChanged(keepsPlaying: Boolean, clock: Long): Step<R> =
        Step(frames.knownFrames.map { (owner, token) -> frames.keepPlayingOrder(owner, token, keepsPlaying, clock) })

    private fun catchUp(owner: R, token: String, reported: Boolean?, keepsPlaying: Boolean, clock: Long): List<PageMediaFrames.Order<R>> =
        if (reported == null || reported == keepsPlaying) emptyList() else listOf(frames.keepPlayingOrder(owner, token, keepsPlaying, clock))

    private fun left(owner: R, message: PageMediaMessage.Left): Step<R> {
        val expected = owner to message.token
        if (message.outcome == PageMediaLeaveOutcome.Held || message.departure != departure || expected !in leftAsked) return Step()
        leftAsked -= expected
        return if (message.outcome == PageMediaLeaveOutcome.Refused) once(Outcome.ResumeRefused) else Step()
    }

    private fun undone(owner: R, message: PageMediaMessage.Undone): Step<R> {
        val expected = owner to message.token
        if (undoAsked[expected] != message.generation) return Step()
        undoAsked -= expected
        val outcomes = ArrayList<Outcome>()
        if (message.resumed > 0) outcomes += once(Outcome.DepartureUndone).outcomes
        if (message.refused > 0) outcomes += once(Outcome.DepartureUndoRefused).outcomes
        return Step(outcomes = outcomes)
    }

    private fun once(outcome: Outcome): Step<R> = if (counted.add(outcome)) Step(outcomes = listOf(outcome)) else Step()

    fun forget(owner: R) {
        asked.entries.removeAll { it.value.owner == owner }
        unconfirmed.removeAll { it.first == owner }
        leftAsked.removeAll { it.first == owner }
        undoAsked.keys.removeAll { it.first == owner }
        if (asked.isEmpty()) answersDueAt = null
    }

    fun forget() {
        away = false
        asked.clear()
        unconfirmed.clear()
        leftAsked.clear()
        undoAsked.clear()
        counted.clear()
        answersDueAt = null
    }

    companion object {
        const val ANSWER_LIMIT_MS = 500L
    }
}
