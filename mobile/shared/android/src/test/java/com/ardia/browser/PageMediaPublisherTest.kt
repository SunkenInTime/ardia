package com.ardia.browser

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PageMediaPublisherTest {
    private fun report(token: String, state: String = "playing", position: Int = 5) =
        PageMediaScript.PREFIX + """{"type":"media","token":"$token","state":"$state","plays":1,"duration":900,"position":$position,"hasVideo":true}"""

    private fun hello(token: String) = PageMediaScript.PREFIX + """{"type":"hello","token":"$token"}"""

    @Test
    fun fullscreenControlsStopWhenTheVideoIsRemovedDespiteCompetingMedia() {
        for ((fullscreen, video) in listOf(false to false, true to false, false to true)) {
            for (owner in listOf("player", "other")) {
                val bench = Bench()
                val page = bench.publisher("page")
                fun heard(body: String, reply: String = "player") = page.heard(PageMediaScript.PREFIX + body, reply, page.currentGeneration)
                heard("""{"type":"media","token":"frame123","state":"playing","playback":1,"position":5,"duration":900,"isFullscreen":true,"hasVideo":true}""")
                assertNotNull(page.videoClock())
                assertTrue(page.fullscreenCommand("seek", 42.0))
                val seek = org.json.JSONObject(bench.posted.last().third.removePrefix(PageMediaScript.PREFIX))
                assertEquals("player", bench.posted.last().second)
                assertEquals("frame123", seek.getString("token"))
                assertEquals("fullscreen:seek", seek.getString("name"))
                assertEquals(1, seek.getInt("stamp"))
                assertEquals(42, seek.getInt("seconds"))
                heard("""{"type":"media","token":"frame123","state":"none"}""")
                val token = if (owner == "player") "frame123" else "audio123"
                heard("""{"type":"media","token":"$token","state":"playing","playback":2,"position":10,"duration":900,"isFullscreen":$fullscreen,"hasVideo":$video}""", owner)
                val before = bench.posted.size
                assertFalse(page.fullscreenCommand("seek", 42.0))
                assertEquals(before, bench.posted.size)
                assertNull(page.videoClock())
                assertTrue(page.command("seek", 42.0))
                assertEquals(owner, bench.posted.last().second)
            }
        }
    }

    private class Bench {
        var now = 0L
        var emitFails = false
        val due = LinkedHashMap<Pair<Int, PageMediaPublisher.Timer>, Long>()
        val publishers = ArrayList<PageMediaPublisher<String>>()
        val emitted = ArrayList<Pair<Long, Map<String, Any?>>>()
        val posted = ArrayList<Triple<Long, String, String>>()
        val claimed = ArrayList<PageMediaIntake.Heard<*>>()

        fun publisher(pageId: String, keepsPlaying: Boolean = false): PageMediaPublisher<String> {
            val index = publishers.size
            return PageMediaPublisher<String>(
                pageId = pageId,
                isPrivate = false,
                keepsPlaying = { keepsPlaying },
                clock = { now },
                wallClock = { now.toDouble() },
                timers = { timer, at -> if (at == null) due.remove(index to timer) else due[index to timer] = at },
                post = { reply, message -> posted += Triple(now, reply, message); true },
                heardBy = { _, heard -> claimed += heard },
                emit = {
                    if (emitFails) throw IllegalStateException("the event could not be sent")
                    emitted += now to it
                },
            ).also { publishers += it }
        }

        fun runUntil(end: Long, each: () -> Unit = { }) {
            while (now < end) {
                for ((key, at) in due.entries.toList()) if (now >= at && due[key] == at) {
                    due.remove(key)
                    publishers[key.first].fire(key.second)
                }
                each()
                now += 1
            }
        }
    }

    @Test
    fun theExactReceiptSurvivesADecoyAndConfirmationClearsTheQueuedPendingEventImmediately() {
        val bench = Bench()
        val page = bench.publisher("page", keepsPlaying = true)
        fun heard(body: String, owner: String = "player") = page.heard(PageMediaScript.PREFIX + body, owner, page.currentGeneration)
        heard("""{"type":"media","token":"frame123","state":"playing","playback":1}""")
        page.systemCommand("systemPause", 1, "frame123") { }
        heard("""{"type":"controlAnswer","token":"frame123","request":1,"playback":1,"accepted":true,"receipt":{"state":"paused","playback":1,"systemPause":1,"position":5}}""")
        assertTrue(bench.emitted.last().second["resumeUntil"] != null)
        heard("""{"type":"media","token":"decoy123","state":"paused","playback":30}""", "decoy")
        bench.runUntil(200)
        assertEquals("frame123", bench.emitted.last().second["frame"])
        assertEquals(1, bench.emitted.last().second["playback"])
        val answered = ArrayList<Boolean>()
        page.systemCommand("systemPlay", 1, "frame123", answered::add)
        heard("""{"type":"media","token":"frame123","state":"playing","playback":2,"systemPlay":2}""")
        heard("""{"type":"controlAnswer","token":"frame123","request":2,"playback":1,"accepted":true,"receipt":{"state":"playing","playback":2,"systemPlay":2}}""")
        assertTrue(answered.isEmpty())
        assertEquals(true, bench.emitted.last().second["controlPending"])
        heard("""{"type":"controlConfirmed","token":"frame123","request":2,"playback":1,"accepted":true,"receipt":{"state":"playing","playback":2}}""")
        assertEquals(listOf(true), answered)
        assertEquals(false, bench.emitted.last().second["controlPending"])
        assertEquals("playing", bench.emitted.last().second["state"])
        bench.runUntil(400)
        assertEquals(false, bench.emitted.last().second["controlPending"])
    }

    @Test
    fun retiringAnOfferFrameRepublishesEvenWhenAnUnrelatedPausedFrameWasAlreadyBest() {
        for (retire in listOf<(PageMediaPublisher<String>) -> Unit>(
            { it.forget("player") },
            { it.heard(PageMediaScript.PREFIX + """{"type":"gone","token":"frame123"}""", "player", it.currentGeneration) },
            { it.documentChanged() },
        )) {
            val bench = Bench()
            val page = bench.publisher("page", keepsPlaying = true)
            page.heard(PageMediaScript.PREFIX + """{"type":"media","token":"frame123","state":"playing","playback":1}""", "player", page.currentGeneration)
            page.systemCommand("systemPause", 1, "frame123") { }
            page.heard(PageMediaScript.PREFIX + """{"type":"controlAnswer","token":"frame123","request":1,"playback":1,"accepted":true,"receipt":{"state":"paused","playback":1,"systemPause":1}}""", "player", page.currentGeneration)
            page.heard(PageMediaScript.PREFIX + """{"type":"media","token":"frame123","state":"paused","playback":1,"systemPause":1}""", "player", page.currentGeneration)
            page.heard(PageMediaScript.PREFIX + """{"type":"media","token":"decoy123","state":"paused","playback":9}""", "decoy", page.currentGeneration)
            bench.runUntil(200)
            assertNotNull(bench.emitted.last().second["resumeUntil"])
            val before = bench.emitted.size
            retire(page)
            assertTrue(bench.emitted.size > before)
            assertNull(bench.emitted.last().second["resumeUntil"])
        }
    }

    @Test
    fun aLateOrBudgetDroppedConfirmationThroughIntakeCancelsTheOriginalRequest() {
        for (drop in listOf(false, true)) {
            val bench = Bench()
            val page = bench.publisher("page", keepsPlaying = true)
            fun heard(body: String) = page.heard(PageMediaScript.PREFIX + body, "player", page.currentGeneration)
            heard("""{"type":"media","token":"frame123","state":"playing","playback":1}""")
            page.systemCommand("systemPause", 1, "frame123") { }
            heard("""{"type":"controlAnswer","token":"frame123","request":1,"playback":1,"accepted":true,"receipt":{"state":"paused","playback":1,"systemPause":1}}""")
            val results = ArrayList<Boolean>()
            page.systemCommand("systemPlay", 1, "frame123", results::add)
            heard("""{"type":"controlAnswer","token":"frame123","request":2,"playback":1,"accepted":true,"receipt":{"state":"playing","playback":2,"systemPlay":2}}""")
            val answer = """{"type":"controlConfirmed","token":"frame123","request":2,"playback":1,"accepted":true,"receipt":{"state":"playing","playback":2}}"""
            if (drop) { repeat(30) { heard("""{"type":"hello","token":"frame123"}""") }; heard(answer) }
            assertTrue(results.isEmpty())
            bench.now = PageMediaControl.COMMAND_MILLIS
            page.fire(PageMediaPublisher.Timer.Control)
            if (!drop) heard(answer)
            assertEquals(listOf(false), results)
            assertTrue(bench.posted.any { it.third.contains("\"name\":\"cancelSystem\"") && it.third.contains("\"request\":2") && it.third.contains("\"stamp\":1") })
            assertEquals(true, bench.emitted.last().second["controlSuppressed"])
        }
    }

    @Test
    fun atomicFloatingActionsUseElementAndWindowWithoutWaitingForPlaybackReports() {
        val bench = Bench()
        val page = bench.publisher("page", keepsPlaying = true)
        page.heard(PageMediaScript.PREFIX + """{"type":"media","token":"frame123","state":"playing","playback":1,"element":1,"hasVideo":true,"isFullscreen":true}""", "player", page.currentGeneration)
        for (action in listOf("bind", "pause", "play", "skip", "pause", "defer", "close")) {
            assertTrue(action, page.floatingCommand("frame123", 1, 1, action, if (action == "skip") 15.0 else null))
        }
        val sent = bench.posted.map { org.json.JSONObject(it.third.removePrefix(PageMediaScript.PREFIX)) }.filter { it.optString("name") == "floating" }
        assertEquals(listOf("bind", "pause", "play", "skip", "pause", "defer", "close"), sent.map { it.getString("action") })
        assertTrue(sent.all { it.getInt("element") == 1 && it.getInt("scope") == 1 && !it.has("stamp") })
        assertFalse(page.floatingCommand("frame123", 1, 1, "bind", null))
        assertTrue(page.floatingCommand("frame123", 1, 2, "bind", null))
        val before = bench.posted.size
        assertFalse(page.floatingCommand("frame123", 1, 1, "close", null))
        assertEquals(before, bench.posted.size)
    }

    @Test
    fun aDeferredFloatingCloseRemainsBoundToItsOldFrameAfterAnotherWindowEnters() {
        val bench = Bench()
        val page = bench.publisher("page", keepsPlaying = true)
        for ((owner, token) in listOf("old" to "frame123", "new" to "other123")) page.heard(PageMediaScript.PREFIX + """{"type":"media","token":"$token","state":"playing","playback":1,"element":1}""", owner, page.currentGeneration)
        assertTrue(page.floatingCommand("frame123", 1, 1, "bind", null))
        assertTrue(page.floatingCommand("frame123", 1, 1, "defer", null))
        assertTrue(page.floatingCommand("other123", 1, 2, "bind", null))
        assertTrue(page.floatingCommand("frame123", 1, 1, "close", null))
        assertTrue(page.floatingCommand("other123", 1, 2, "pause", null))
        assertFalse(page.floatingCommand("frame123", 1, 1, "play", null))
    }

    @Test
    fun acknowledgedReceiptsRemainTheFrameStateWithoutDependingOnLaterOrdinaryReports() {
        val bench = Bench()
        val page = bench.publisher("page", keepsPlaying = true)
        fun heard(body: String) = page.heard(PageMediaScript.PREFIX + body, "player", page.currentGeneration)
        heard("""{"type":"media","token":"frame123","state":"playing","playback":1,"plays":1}""")
        page.transferring()
        page.systemCommand("systemPause", 1, "frame123") { }
        heard("""{"type":"controlAnswer","token":"frame123","request":1,"playback":1,"accepted":true,"receipt":{"state":"paused","playback":1,"systemPause":1,"plays":1}}""")
        page.systemCommand("systemPlay", 1, "frame123") { }
        heard("""{"type":"controlAnswer","token":"frame123","request":2,"playback":1,"accepted":true,"receipt":{"state":"playing","playback":2,"plays":2}}""")
        heard("""{"type":"controlConfirmed","token":"frame123","request":2,"playback":1,"accepted":true,"receipt":{"state":"playing","playback":2,"plays":2}}""")
        bench.now = PageMediaControl.COMMAND_MILLIS
        page.fire(PageMediaPublisher.Timer.Control)
        assertEquals("playing", bench.emitted.last().second["state"])
        assertEquals(2, bench.emitted.last().second["playback"])
        assertEquals(false, bench.emitted.last().second["controlSuppressed"])
        heard("""{"type":"media","token":"frame123","state":"playing","playback":2,"plays":2}""")
        bench.runUntil(3_200)
        assertEquals("playing", bench.emitted.last().second["state"])
        assertEquals(false, bench.emitted.last().second["controlSuppressed"])
    }

    @Test
    fun aPageStartStopsThePagesSoundBeforeItSaysNothingPlays() {
        val steps = ArrayList<String>()
        val page = PageMediaPublisher<String>(
            pageId = "page",
            isPrivate = false,
            clock = { 5_000L },
            wallClock = { 5_000.0 },
            timers = { _, _ -> },
            post = { _, _ -> true },
            heardBy = { _, _ -> },
            emit = { if (it["name"] == PageMediaPublisher.EVENT) steps += "media ${it["state"]}" },
            documentStarting = { steps += "sound reset" },
        )
        page.heard(report("oldframe"), "top", page.currentGeneration)
        assertEquals(listOf("media playing"), steps)
        steps.clear()
        page.documentChanged()
        assertEquals(listOf("sound reset", "media none"), steps)
    }

    @Test
    fun aPlayersFirstReportIsHeardDespiteIdleHellosFillingEverySecond() {
        val bench = Bench()
        val page = bench.publisher("page")
        val generation = page.currentGeneration
        var answered = 0
        bench.runUntil(10_000) {
            if (bench.now % 1_000 == 0L) for (index in 0 until 20) page.heard(hello("ad${index.toString().padStart(6, '0')}"), "ad$index", generation)
            if (bench.now == 1L) page.heard(report("pppppppp"), "player", generation)
            for ((at, reply, message) in bench.posted.filter { it.first == bench.now - 5 }) {
                if (reply == "player" && message.contains("\"name\":\"report\"") && message.contains("pppppppp")) {
                    answered += 1
                    page.heard(report("pppppppp"), "player", generation)
                }
                assertEquals(bench.now - 5, at)
            }
        }
        assertEquals(0, answered)
        assertEquals(1L to "playing", bench.emitted.first().let { it.first to it.second["state"] })
        assertTrue(bench.claimed.any { it.publish && it.frame?.reply == "player" })
    }

    @Test
    fun aFirstReportRefusedWhenItsAllowanceIsFullIsAskedForAgainAndHeard() {
        val bench = Bench()
        val page = bench.publisher("page")
        val generation = page.currentGeneration
        var answered = 0
        bench.runUntil(10_000) {
            if (bench.now % 1_000 == 0L) {
                for (index in 0 until 20) page.heard(hello("ad${index.toString().padStart(6, '0')}"), "ad$index", generation)
                for (index in 0 until PageMediaBudget.FIRST_REPORTS) page.heard(report("first${index.toString().padStart(3, '0')}", state = "none"), "first$index", generation)
            }
            if (bench.now == 1L) page.heard(report("pppppppp"), "player", generation)
            for ((_, reply, message) in bench.posted.filter { it.first == bench.now - 5 }) {
                if (reply == "player" && message.contains("\"name\":\"report\"") && message.contains("pppppppp")) {
                    answered += 1
                    page.heard(report("pppppppp"), "player", generation)
                }
            }
        }
        assertEquals(1, answered)
        assertTrue(bench.posted.first().first <= 1_000)
        assertEquals("playing", bench.emitted.last().second["state"])
        assertTrue(bench.claimed.any { it.publish && it.frame?.reply == "player" })
    }

    @Test
    fun aRetiredPagesTrailingEventNeverClearsItsReplacement() {
        val bench = Bench()
        val old = bench.publisher("page")
        old.heard(report("oooooooo", position = 1), "player", old.currentGeneration)
        bench.now = 5
        old.heard(report("oooooooo", position = 2), "player", old.currentGeneration)
        bench.now = 10
        old.ended()
        assertEquals(listOf(0L to "playing", 10L to "none"), bench.emitted.map { it.first to it.second["state"] })
        assertTrue(bench.due.keys.none { it.first == 0 })
        bench.now = 20
        val replacement = bench.publisher("page")
        replacement.heard(report("nnnnnnnn"), "player", replacement.currentGeneration)
        bench.runUntil(1_000)
        assertEquals(listOf("playing", "none", "playing"), bench.emitted.map { it.second["state"] })
        assertEquals("playing", bench.emitted.last().second["state"])
    }

    @Test
    fun aMessageFromATornDownWebViewIsDroppedAndTheRevivedOneIsHeard() {
        val bench = Bench()
        val page = bench.publisher("page")
        val first = page.currentGeneration
        page.heard(report("aaaaaaaa"), "player", first)
        bench.now = 200
        page.ended()
        val second = page.currentGeneration
        assertTrue(page.heard(report("aaaaaaaa", position = 9), "player", first))
        assertEquals("none", bench.emitted.last().second["state"])
        assertTrue(bench.due.isEmpty())
        bench.now = 400
        page.heard(report("bbbbbbbb"), "player2", second)
        assertEquals("playing", bench.emitted.last().second["state"])
    }

    @Test
    fun anEndedPageWithNothingReportedSendsNoEvent() {
        val bench = Bench()
        val page = bench.publisher("page")
        page.ended()
        assertTrue(bench.emitted.isEmpty())
        assertFalse(page.heard("something else", "frame", page.currentGeneration))
        assertNull(bench.due.entries.firstOrNull())
    }

    @Test
    fun aTrailingEventStillDeliversTheLastStateWhileThePageLives() {
        val bench = Bench()
        val page = bench.publisher("page")
        page.heard(report("aaaaaaaa", position = 1), "player", page.currentGeneration)
        bench.now = 30
        page.heard(report("aaaaaaaa", position = 4), "player", page.currentGeneration)
        assertNotNull(bench.due[0 to PageMediaPublisher.Timer.Event])
        bench.runUntil(200)
        assertEquals(listOf(0L to 1.0, 100L to 4.0), bench.emitted.map { it.first to it.second["position"] })
    }

    @Test
    fun aClearStillWaitingToBeSentIsSentWhenThePageIsTornDown() {
        val bench = Bench()
        val page = bench.publisher("page")
        page.heard(report("aaaaaaaa"), "player", page.currentGeneration)
        bench.now = 5
        page.heard(report("aaaaaaaa", state = "none"), "player", page.currentGeneration)
        assertEquals(listOf("playing"), bench.emitted.map { it.second["state"] })
        bench.now = 10
        page.ended()
        assertEquals(listOf(0L to "playing", 10L to "none"), bench.emitted.map { it.first to it.second["state"] })
        assertTrue(bench.due.isEmpty())
        bench.runUntil(1_000)
        assertEquals(2, bench.emitted.size)
    }

    @Test
    fun aClearThatCouldNotBeSentIsSentWhenThePageIsTornDown() {
        val bench = Bench()
        val page = bench.publisher("page")
        page.heard(report("aaaaaaaa"), "player", page.currentGeneration)
        bench.now = 200
        bench.emitFails = true
        assertTrue(runCatching { page.heard(report("aaaaaaaa", state = "none"), "player", page.currentGeneration) }.isFailure)
        bench.emitFails = false
        bench.now = 210
        page.ended()
        assertEquals(listOf(0L to "playing", 210L to "none"), bench.emitted.map { it.first to it.second["state"] })
    }

    @Test
    fun aPlayingPageReportsItsMediaUnderItsNewName() {
        val bench = Bench()
        val page = bench.publisher("peek")
        page.renamed("early")
        assertTrue(bench.emitted.isEmpty())
        page.heard(report("frame123"), "player", page.currentGeneration)
        bench.runUntil(1_000)
        assertEquals("early", bench.emitted.last().second["pageId"])
        page.renamed("tab")
        assertEquals("tab", bench.emitted.last().second["pageId"])
        assertEquals("playing", bench.emitted.last().second["state"])
        page.documentChanged()
        assertEquals("tab", bench.emitted.last().second["pageId"])
        assertEquals("none", bench.emitted.last().second["state"])
    }

    @Test
    fun mediaWaitingToBeReportedFollowsThePageToItsNewName() {
        val bench = Bench()
        val page = bench.publisher("peek")
        page.heard(report("frame123"), "player", page.currentGeneration)
        bench.now = 200
        page.heard(report("frame123", state = "none"), "player", page.currentGeneration)
        assertEquals("none", bench.emitted.last().second["state"])
        bench.now = 220
        page.heard(report("frame123", position = 6), "player", page.currentGeneration)
        assertEquals("none", bench.emitted.last().second["state"])
        val before = bench.emitted.size
        val claims = bench.claimed.size
        page.renamed("tab")
        bench.runUntil(1_000)
        val after = bench.emitted.drop(before).map { it.second }
        assertEquals(listOf("tab" to "playing"), after.map { it["pageId"] to it["state"] })
        assertTrue(bench.claimed.drop(claims).any { it.publish && it.frame != null })
    }
}
