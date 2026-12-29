package com.ardia.browser

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PageMediaIntakeTest {
    private fun report(state: String, plays: Int, position: Int = 5, token: String = "aaaaaaaa") =
        PageMediaScript.PREFIX + """{"type":"media","token":"$token","state":"$state","plays":$plays,"duration":900,"position":$position,"hasVideo":true}"""

    private fun hello(token: String) = PageMediaScript.PREFIX + """{"type":"hello","token":"$token"}"""

    private fun gone(token: String) = PageMediaScript.PREFIX + """{"type":"gone","token":"$token"}"""

    private class Page(val id: String) : DiscardablePage {
        override var isLive = false
        override fun makeLive() {
            isLive = true
        }
        override fun discard() {
            isLive = false
        }
    }

    private fun perSecond(times: List<Long>): Int = times.maxOfOrNull { start -> times.count { it in start until start + 1_000 } } ?: 0

    private class Scene(val keeper: PageMediaKeeper = PageMediaKeeper()) {
        var now = 0L
        var scheduled: Long? = null
        val roster = LivePageRoster<Page>(6) { keeper.kept(now) }
        val intakes = LinkedHashMap<String, PageMediaIntake<String>>()
        val events = LinkedHashMap<String, PageMediaEvents<Map<String, Any?>>>()
        val parses = LinkedHashMap<String, ArrayList<Long>>()
        val sent = LinkedHashMap<String, ArrayList<Map<String, Any?>>>()
        val sentAt = LinkedHashMap<String, ArrayList<Long>>()
        val settler = PageMediaSettler(keeper, roster, { now }, { scheduled = it }, { }, { })

        fun page(id: String) {
            roster.register(Page(id), id)
            roster.activate(id)
            intakes[id] = PageMediaIntake()
            events[id] = PageMediaEvents()
            parses[id] = ArrayList()
            sent[id] = ArrayList()
            sentAt[id] = ArrayList()
        }

        fun offer(id: String, frame: String, data: String) {
            val heard = intakes.getValue(id).offer(frame, data, now, now.toDouble()) ?: return
            parses.getValue(id) += now
            deliver(id, heard)
        }

        fun deliver(id: String, heard: PageMediaIntake.Heard<String>?) {
            heard ?: return
            if (!heard.publish && !heard.renewed) return
            if (keeper.take(id, heard, now)) settler.settle()
            if (heard.publish) events.getValue(id).offer(PageMediaPublisher.payload(id, false, heard.frame), now)?.let { send(id, it) }
        }

        private fun send(id: String, event: Map<String, Any?>) {
            sent.getValue(id) += event
            sentAt.getValue(id) += now
        }

        fun tick() {
            if (scheduled?.let { now >= it } == true) settler.settle()
            for ((id, intake) in intakes) if (intake.settleAt?.let { now >= it } == true) deliver(id, intake.settle(now))
            for ((id, coalescer) in events) if (coalescer.dueAt?.let { now >= it } == true) coalescer.due(now)?.let { send(id, it) }
        }
    }

    @Test
    fun aPauseAndPlayWhileTheWebViewMovesKeepTheSession() {
        val intake = PageMediaIntake<String>()
        assertTrue(intake.offer("top", report("playing", 1), 10, 10.0)!!.publish)
        intake.frames.transferring(610)
        assertFalse(intake.offer("top", report("paused", 1), 20, 20.0)!!.publish)
        intake.offer("top", report("playing", 2), 30, 30.0)
        assertEquals(PageMediaState.Playing, intake.frames.best()!!.report.state)
        assertEquals(10L, intake.frames.best()!!.startedAt)
        assertEquals(10.0, intake.frames.best()!!.startedWallMs, 0.0)
    }

    @Test
    fun manyTurnsWhileTheWebViewMovesKeepTheSession() {
        val intake = PageMediaIntake<String>()
        intake.offer("top", report("playing", 1), 10, 10.0)
        intake.frames.transferring(610)
        listOf("paused" to 1, "playing" to 2, "paused" to 2, "playing" to 3, "paused" to 3).forEachIndexed { index, (state, plays) ->
            intake.offer("top", report(state, plays), 20L + index * 10, 20.0 + index * 10)
        }
        assertEquals(PageMediaState.Playing, intake.frames.best()!!.report.state)
        assertEquals(10L, intake.frames.best()!!.startedAt)
        intake.offer("top", report("playing", 4), 300, 300.0)
        assertEquals(10L, intake.frames.best()!!.startedAt)
        assertEquals(10.0, intake.frames.best()!!.startedWallMs, 0.0)
    }

    @Test
    fun spacedKeysWhileTheWebViewMovesKeepTheSession() {
        val intake = PageMediaIntake<String>()
        intake.offer("top", report("playing", 1), 10, 10.0)
        intake.frames.transferring(610)
        intake.offer("top", PageMediaScript.PREFIX + """{"type":"media","token":"aaaaaaaa","state": "paused","plays":1,"duration":900,"position":5,"hasVideo":true}""", 20, 20.0)
        intake.offer("top", PageMediaScript.PREFIX + """{"type":"media","token":"aaaaaaaa","state": "playing","plays":2,"duration":900,"position":5,"hasVideo":true}""", 30, 30.0)
        assertEquals(PageMediaState.Playing, intake.frames.best()!!.report.state)
        assertEquals(10L, intake.frames.best()!!.startedAt)
    }

    @Test
    fun aPauseThatOutlastsTheMoveEndsTheSession() {
        val intake = PageMediaIntake<String>()
        intake.offer("top", report("playing", 1), 10, 10.0)
        intake.frames.transferring(610)
        intake.offer("top", report("paused", 1), 20, 20.0)
        assertEquals(PageMediaState.Playing, intake.frames.best()!!.report.state)
        assertEquals(610L, intake.settleAt)
        assertNull(intake.settle(609))
        assertNotNull(intake.settle(610))
        assertEquals(PageMediaState.Paused, intake.frames.best()!!.report.state)
        intake.offer("top", report("playing", 2), 700, 700.0)
        assertEquals(700L, intake.frames.best()!!.startedAt)
    }

    @Test
    fun aPauseOutsideAMoveEndsTheSession() {
        val intake = PageMediaIntake<String>()
        intake.offer("top", report("playing", 1), 10, 10.0)
        intake.offer("top", report("paused", 1), 20, 20.0)
        intake.offer("top", report("playing", 2), 30, 30.0)
        assertEquals(30L, intake.frames.best()!!.startedAt)
        assertEquals(30.0, intake.frames.best()!!.startedWallMs, 0.0)
    }

    @Test
    fun aPlayingReportInsideTheWindowKeepsTheSessionWhenTheWindowEnds() {
        val intake = PageMediaIntake<String>()
        intake.offer("top", report("playing", 1), 10, 10.0)
        intake.frames.transferring(610)
        intake.offer("top", report("paused", 1), 550, 550.0)
        intake.offer("top", report("playing", 2), 600, 600.0)
        assertNull(intake.settleAt)
        assertNull(intake.settle(610))
        assertEquals(PageMediaState.Playing, intake.frames.best()!!.report.state)
        assertEquals(10L, intake.frames.best()!!.startedAt)
        assertEquals(10.0, intake.frames.best()!!.startedWallMs, 0.0)
    }

    @Test
    fun aFrameThatStartsLastIsChosenAlthoughItReportedEarlier() {
        val intake = PageMediaIntake<String>()
        intake.offer("quiet", hello("qqqqqqqq"), 0, 0.0)
        intake.offer("a", report("paused", 0, token = "aaaaaaa1"), 10, 10.0)
        intake.offer("b", report("playing", 1, token = "bbbbbbb1"), 20, 20.0)
        intake.offer("a", report("playing", 1, token = "aaaaaaa1"), 30, 30.0)
        assertEquals("a", intake.frames.best()?.reply)
        assertEquals(30L, intake.frames.best()!!.startedAt)
        assertEquals("a", intake.frames.order("pause", null)!!.reply)
    }

    @Test
    fun aReportThatArrivesAfterTheWindowStartsANewSession() {
        val intake = PageMediaIntake<String>()
        intake.offer("top", report("playing", 1), 10, 10.0)
        intake.frames.transferring(610)
        intake.offer("top", report("paused", 1), 550, 550.0)
        intake.offer("top", report("paused", 1), 600, 600.0)
        intake.settle(610)
        assertEquals(PageMediaState.Paused, intake.frames.best()!!.report.state)
        intake.offer("top", report("playing", 2), 640, 640.0)
        assertEquals(PageMediaState.Playing, intake.frames.best()!!.report.state)
        assertEquals(640L, intake.frames.best()!!.startedAt)
        assertEquals(640.0, intake.frames.best()!!.startedWallMs, 0.0)
    }

    @Test
    fun aReportThatArrivesAfterTheWindowStartsANewSessionWhenTheSettleRunsLate() {
        val intake = PageMediaIntake<String>()
        intake.offer("top", report("playing", 1), 10, 10.0)
        intake.frames.transferring(610)
        intake.offer("top", report("paused", 1), 550, 550.0)
        intake.offer("top", report("paused", 1), 600, 600.0)
        intake.offer("top", report("playing", 2), 640, 640.0)
        assertEquals(PageMediaState.Playing, intake.frames.best()!!.report.state)
        assertEquals(640L, intake.frames.best()!!.startedAt)
        assertNull(intake.settleAt)
    }

    @Test
    fun twoPagesReportingOutOfStepStayWithinTheirBudgetsAndTenEventsASecond() {
        val scene = Scene()
        scene.page("a")
        scene.page("b")
        while (scene.now < 3_000) {
            scene.tick()
            val position = (scene.now / 10).toInt()
            if (scene.now % 20 == 0L) scene.offer("a", "player", report("playing", 1, position))
            if (scene.now % 20 == 10L) scene.offer("b", "player", report("playing", 1, position))
            scene.now += 1
        }
        for (id in listOf("a", "b")) {
            assertTrue("$id parsed ${perSecond(scene.parses.getValue(id))} in a second", perSecond(scene.parses.getValue(id)) <= PageMediaBudget.PER_MEDIA_FRAME + 1)
            assertTrue("$id sent ${perSecond(scene.sentAt.getValue(id))} events in a second", perSecond(scene.sentAt.getValue(id)) <= PageMediaEvents.MOST_PER_SECOND)
        }
    }

    @Test
    fun eightFramesLapsingTenMillisecondsApartStayWithinTheBounds() {
        val scene = Scene()
        scene.page("page")
        val tokens = List(8) { "frame00$it" }
        val goneAt = (0 until 8).associateBy { 60_195L + it * 10 }
        while (scene.now < 61_400) {
            scene.tick()
            for (index in 0 until 8) {
                if (scene.now == 170L - index * 10) scene.offer("page", "f$index", report("playing", 1, 0, tokens[index]))
                if (scene.now == 200L + index * 10) scene.offer("page", "f$index", report("playing", 1, 1, tokens[index]))
            }
            goneAt[scene.now]?.let { index -> scene.offer("page", "f$index", gone(tokens[index])) }
            if (scene.now >= 60_000 && scene.now % 20 == 0L) scene.offer("page", "idle", hello("idle0000"))
            scene.now += 1
        }
        val parses = scene.parses.getValue("page").filter { it >= 60_000 }
        val sentAt = scene.sentAt.getValue("page").filter { it >= 60_000 }
        assertTrue("${perSecond(parses)} parses in a second", perSecond(parses) <= PageMediaBudget.MOST_PER_SECOND)
        assertTrue("${perSecond(sentAt)} events in a second", perSecond(sentAt) <= PageMediaEvents.MOST_PER_SECOND)
        assertNull(scene.intakes.getValue("page").frames.best())
        assertEquals("none", scene.sent.getValue("page").last()["state"])
        assertEquals(emptySet<String>(), scene.keeper.kept(scene.now).firm)
    }

    @Test
    fun aRenewalJustBeforeALapseOutlivesATrimThatReadsTheClockLater() {
        var now = 0L
        var reads = 0
        val keeper = PageMediaKeeper()
        val roster = LivePageRoster<Page>(1) { keeper.kept(now) }
        val music = Page("music")
        roster.register(music, "music")
        roster.register(Page("other"), "other")
        val intake = PageMediaIntake<String>()
        val settler = PageMediaSettler(keeper, roster, { reads += 1; if (reads == 1) now - 1 else now }, { }, { }, { })
        keeper.take("music", intake.offer("player", report("playing", 1), 0, 0.0)!!, 0)
        roster.activate("music")
        roster.activate("other")
        assertTrue(music.isLive)
        intake.offer("ad", hello("adadadad"), 59_950, 59_950.0)
        intake.offer("player", report("playing", 1), 59_990, 59_990.0)?.let { keeper.take("music", it, 59_990) }
        now = PageMediaKeeper.CLAIM_LIFETIME_MS
        settler.settle()
        assertEquals(setOf("music"), keeper.kept(now).firm)
        assertTrue(music.isLive)
    }

    @Test
    fun idleFramesAnnouncingThemselvesNeverPushOutThePlayer() {
        val intake = PageMediaIntake<String>()
        intake.offer("player", report("playing", 1), 10, 10.0)
        for (index in 0 until 40) intake.offer("ad$index", hello("ad${index.toString().padStart(6, '0')}"), 20L + index, 20.0 + index)
        assertEquals("player", intake.frames.best()?.reply)
    }

    @Test
    fun aFloodOfIdleFramesNeverSpendsAPlayersBudget() {
        val intake = PageMediaIntake<String>()
        var taken = 0
        for (now in 0L until 2_000L) {
            for (index in 0 until 10) intake.offer("ad$index", hello("ad${index.toString().padStart(6, '0')}"), now, now.toDouble())
            if (now % 100 == 0L) intake.offer("player", report("playing", 1, (now / 100).toInt()), now, now.toDouble())?.let { taken += 1 }
        }
        assertEquals(20, taken)
        assertEquals(19.0, intake.frames.best()!!.report.position, 0.0)
    }

    @Test
    fun aFloodingPlayerLosesOnlyItsOwnMessagesAndIsAskedAgainWhenItsBudgetFrees() {
        val intake = PageMediaIntake<String>()
        intake.offer("music", report("playing", 1, 0, "mmmmmmmm"), 0, 0.0)
        var musicTaken = 0
        for (now in 1L until 500L) {
            intake.offer("flood", report("playing", 1, now.toInt(), "ffffffff"), now, now.toDouble())
            if (now % 100 == 0L) intake.offer("music", report("playing", 1, now.toInt(), "mmmmmmmm"), now, now.toDouble())?.let { musicTaken += 1 }
        }
        assertEquals(4, musicTaken)
        assertTrue(intake.frames.best()!!.report.position < 499.0)
        val owedAt = intake.owedAt(500)!!
        assertTrue(owedAt in 1_000L..1_100L)
        assertEquals(emptyList<PageMediaFrames.Order<String>>(), intake.owedOrders(owedAt - 1))
        val orders = intake.owedOrders(owedAt)
        assertEquals(listOf("flood"), orders.map { it.reply })
        assertEquals("report", org.json.JSONObject(orders.single().message.removePrefix(PageMediaScript.PREFIX)).getString("name"))
        assertNull(intake.owedAt(owedAt))
        intake.offer("flood", report("playing", 1, 499, "ffffffff"), owedAt, owedAt.toDouble())
        assertEquals(499.0, intake.frames.best()!!.report.position, 0.0)
    }

    @Test
    fun aPageAtEveryBudgetParsesAtMostTheWorstCaseInAnySecond() {
        val intake = PageMediaIntake<String>()
        val parses = ArrayList<Long>()
        for (index in 0 until 8) intake.offer("f$index", report("playing", 1, 0, "frame00$index"), index.toLong(), index.toDouble())
        for (now in 8L until 3_000L) {
            for (index in 0 until 8) intake.offer("f$index", report("playing", 1, now.toInt(), "frame00$index"), now, now.toDouble())?.let { parses += now }
            for (index in 0 until 30) intake.offer("ad$index", hello("ad${index.toString().padStart(6, '0')}"), now, now.toDouble())?.let { parses += now }
            for (index in 0 until 30) intake.offer("first$index", report("none", 1, 0, "first${index.toString().padStart(3, '0')}"), now, now.toDouble())?.let { parses += now }
            for (index in 0 until 30) intake.offer("top", hello("toptop"), now, now.toDouble(), fromTop = true)?.let { parses += now }
            for (order in intake.owedOrders(now)) {
                val token = org.json.JSONObject(order.message.removePrefix(PageMediaScript.PREFIX)).getString("token")
                intake.offer(order.reply, report("none", 1, 0, token), now, now.toDouble())?.let { parses += now }
            }
        }
        assertEquals(PageMediaBudget.MOST_PER_SECOND, perSecond(parses))
        assertEquals(212, PageMediaBudget.MOST_PER_SECOND)
    }

    @Test
    fun thePagesOwnPlayerIsHeardKeptAndPreferredWhileItsFramesCrowdEveryBound() {
        val intake = PageMediaIntake<String>()
        fun ad(index: Int, now: Long, plays: Int = 1) = intake.offer("ad$index", report("playing", plays, 0, "adframe${index.toString().padStart(3, '0')}"), now, now.toDouble())
        for (index in 0 until 30) ad(index, 0)
        intake.offer("top", report("paused", 1, 0, "toppage"), 0, 0.0, fromTop = true)
        assertTrue(intake.frames.holds("top"))
        for (second in 1L..4L) for (index in 0 until 30) ad(index, second * 1_000)
        assertTrue(intake.frames.holds("top"))
        assertEquals(PageMediaFrames.REPORTING_FRAMES, intake.frames.reporting)
        val held = (0 until 30).first { intake.frames.holds("ad$it") }
        ad(held, 5_000, plays = 2)
        intake.offer("top", report("playing", 2, 0, "toppage"), 5_000, 5_000.0, fromTop = true)
        assertEquals("top", intake.frames.best()!!.reply)
    }

    @Test
    fun aReplyInsideTheAnswerWindowIsPublishedEvenWhenUnchanged() {
        val intake = PageMediaIntake<String>()
        assertTrue(intake.offer("top", report("playing", 1), 0, 0.0)!!.publish)
        assertFalse(intake.offer("top", report("playing", 1), 100, 100.0)!!.publish)
        intake.answerExpected(3_000)
        assertTrue(intake.offer("top", report("playing", 1), 2_990, 2_990.0)!!.publish)
        assertFalse(intake.offer("top", report("playing", 1), 3_000, 3_000.0)!!.publish)
    }

    @Test
    fun aCoalescedEventCarriesTheLatestStateWithItsOwnSampleTime() {
        val intake = PageMediaIntake<String>()
        val events = PageMediaEvents<Map<String, Any?>>()
        val first = intake.offer("top", report("playing", 1, position = 5), 0, 1_000.0)!!
        assertNotNull(events.offer(PageMediaPublisher.payload("page", false, first.frame), 0))
        val second = intake.offer("top", report("playing", 1, position = 7), 20, 1_020.0)!!
        assertNull(events.offer(PageMediaPublisher.payload("page", false, second.frame), 20))
        val third = intake.offer("top", report("playing", 1, position = 9), 40, 1_040.0)!!
        assertNull(events.offer(PageMediaPublisher.payload("page", false, third.frame), 40))
        assertEquals(100L, events.dueAt)
        assertNull(events.due(99))
        val trailing = events.due(100)!!
        assertEquals(9.0, trailing["position"])
        assertEquals(1_040.0, trailing["at"])
        assertNull(events.dueAt)
    }

    @Test
    fun aRenewedClaimThatHadLapsedAsksForTheSettleThatParksIt() {
        val keeper = PageMediaKeeper()
        val intake = PageMediaIntake<String>()
        assertTrue(keeper.take("video", intake.offer("player", report("playing", 1), 0, 0.0)!!, 0))
        val lapsed = PageMediaKeeper.CLAIM_LIFETIME_MS + 1
        assertFalse(keeper.parks("video", lapsed))
        val renewal = intake.offer("player", report("playing", 1), lapsed, lapsed.toDouble())!!
        assertFalse(renewal.publish)
        assertTrue(keeper.take("video", renewal, lapsed))
        assertTrue(keeper.parks("video", lapsed))
    }

    @Test
    fun anUnchangedAnswerToARefreshRenewsTheClaimThroughTheSettler() {
        var now = 0L
        var scheduled: Long? = null
        val keeper = PageMediaKeeper()
        val intake = PageMediaIntake<String>()
        val roster = LivePageRoster<Page>(6) { keeper.kept(now) }
        roster.register(Page("music"), "music")
        roster.activate("music")
        val refreshed = ArrayList<String>()
        val settler = PageMediaSettler(keeper, roster, { now }, { scheduled = it }, { }, { id ->
            refreshed += id
            intake.offer("player", report("playing", 1), now, now.toDouble())?.let { keeper.take(id, it, now) }
        })
        keeper.take("music", intake.offer("player", report("playing", 1), now, now.toDouble())!!, now)
        settler.settle()
        repeat(4) {
            now = scheduled!!
            settler.settle()
        }
        assertEquals(listOf("music", "music", "music", "music"), refreshed)
        assertTrue(now >= PageMediaKeeper.CLAIM_LIFETIME_MS)
        assertEquals(setOf("music"), keeper.kept(now).firm)
    }

    @Test
    fun aPausedPageKeptPastTheLimitLeavesAtTheScheduledCheckWithoutATabChange() {
        var now = 0L
        var scheduled: Long? = null
        val keeper = PageMediaKeeper()
        val roster = LivePageRoster<Page>(2) { keeper.kept(now) }
        val pages = List(3) { Page("t$it").also { page -> roster.register(page, page.id) } }
        keeper.claim("t0", PageMediaKeeper.Claim(playing = false, hasVideo = false, startedAt = 0, pausedAt = 0), now)
        keeper.claim("t1", PageMediaKeeper.Claim(playing = false, hasVideo = false, startedAt = 0, pausedAt = 10), now)
        for (page in pages) roster.activate(page.id)
        assertEquals(3, roster.liveIds.size)
        val settler = PageMediaSettler(keeper, roster, { now }, { scheduled = it }, { }, { })
        settler.settle()
        now = scheduled!!
        assertEquals(PageMediaKeeper.PAUSED_FOR_MS, now)
        settler.settle()
        assertFalse(pages[0].isLive)
        assertEquals(listOf("t1", "t2"), roster.liveIds)
    }
}
