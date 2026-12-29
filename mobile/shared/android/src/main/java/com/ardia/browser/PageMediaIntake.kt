package com.ardia.browser

class PageMediaIntake<R : Any> {
    data class Heard<R>(val publish: Boolean, val renewed: Boolean, val frame: PageMediaFrames.Frame<R>?, val message: PageMediaMessage? = null, val resumeUntil: Long? = null)

    private var top: R? = null
    val frames = PageMediaFrames<R> { it == top }
    private val budget = PageMediaBudget<R>(frames::holds, isTop = { it == top })
    private val owed = LinkedHashSet<R>()
    private val unheard = LinkedHashMap<R, String>()
    private var topUnheard: String? = null
    private var sent: Pair<PageMediaReport, Double>? = null
    private var answeredUntil = Long.MIN_VALUE

    val settleAt: Long? get() = frames.nextSettle

    fun owedAt(now: Long): Long? {
        val frames = owed.minOfOrNull { budget.freeAt(it, now) }
        val first = if (unheard.isEmpty()) null else budget.askFreeAt(now)
        val topFirst = top?.takeIf { topUnheard != null }?.let { budget.freeAt(it, now) }
        return listOfNotNull(frames, first, topFirst).minOrNull()
    }

    fun answerExpected(until: Long) {
        answeredUntil = until
    }

    fun offer(sender: R, data: String, now: Long, wallMs: Double, fromTop: Boolean = false): Heard<R>? {
        val replaced = fromTop && replaceTop(sender)
        val dropped = { if (replaced) heard(renewed = false, answering = false) else null }
        val holds = frames.holds(sender)
        val firstReport = if (holds) null else PageMediaMessage.firstReportToken(data)
        if (!budget.allows(sender, firstReport != null, now)) {
            if (holds) owed += sender else if (firstReport != null && sender == top) topUnheard = firstReport else if (firstReport != null) remember(sender, firstReport)
            return dropped()
        }
        val message = PageMediaMessage.parse(data) ?: return dropped()
        frames.settle(now)
        frames.heard(message, sender, now, wallMs)
        if (message is PageMediaMessage.Report) {
            owed -= sender
            unheard -= sender
            if (sender == top) topUnheard = null
        }
        val owned = message.takeIf { frames.owns(sender, it.token) }
        return heard(message is PageMediaMessage.Report && frames.best()?.reply == sender, now < answeredUntil).copy(message = owned)
    }

    private fun replaceTop(sender: R): Boolean {
        val previous = top
        if (sender == previous) return false
        top = sender
        topUnheard = null
        previous ?: return false
        val held = frames.holds(previous)
        frames.drop(previous)
        return held
    }

    fun settle(now: Long): Heard<R>? = if (frames.settle(now)) heard(renewed = false, answering = false) else null

    fun owedOrders(now: Long): List<PageMediaFrames.Order<R>> {
        val due = owed.filter { budget.freeAt(it, now) <= now }
        owed -= due.toSet()
        val orders = due.mapNotNull { frames.refreshOrder(it) }.toMutableList()
        val topSender = top
        val topToken = topUnheard
        if (topSender != null && topToken != null && budget.freeAt(topSender, now) <= now) {
            topUnheard = null
            orders += PageMediaFrames.order(topSender, topToken, PageMediaFrames.REFRESH_COMMAND)
        }
        while (unheard.isNotEmpty()) {
            val (sender, token) = unheard.entries.first()
            if (!budget.ask(sender, now)) break
            unheard -= sender
            orders += PageMediaFrames.order(sender, token, PageMediaFrames.REFRESH_COMMAND)
        }
        return orders
    }

    private fun remember(sender: R, token: String) {
        if (sender in unheard || unheard.size < UNHEARD_FRAMES) unheard[sender] = token
    }

    fun end(): Heard<R> {
        top = null
        topUnheard = null
        frames.clear()
        owed.clear()
        unheard.clear()
        answeredUntil = Long.MIN_VALUE
        return heard(renewed = false, answering = false)
    }

    fun forget(sender: R): Heard<R> {
        frames.forget(sender)
        owed -= sender
        unheard -= sender
        if (sender == top) {
            top = null
            topUnheard = null
        }
        return heard(renewed = false, answering = false)
    }

    private fun heard(renewed: Boolean, answering: Boolean): Heard<R> {
        val frame = frames.best()
        val next = frame?.let { it.report to it.startedWallMs }
        val publish = (next != sent && (next != null || sent != null)) || (answering && next != null)
        sent = next
        return Heard(publish, renewed && frame != null, frame)
    }

    companion object {
        const val UNHEARD_FRAMES = 16
    }
}
