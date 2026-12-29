package com.ardia.browser

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class PageMediaAwayTest {
    private fun report(token: String, state: String = "playing", keepsPlaying: Boolean? = null) =
        PageMediaScript.PREFIX + JSONObject().put("type", "media").put("token", token).put("state", state).put("plays", 1).put("duration", 900).put("position", 5).put("hasVideo", true)
            .apply { if (keepsPlaying != null) put("keepsPlaying", keepsPlaying) }

    private fun hello(token: String, keepsPlaying: Boolean? = null) =
        PageMediaScript.PREFIX + JSONObject().put("type", "hello").put("token", token).apply { if (keepsPlaying != null) put("keepsPlaying", keepsPlaying) }

    private fun answer(token: String, asked: Int, value: Int) = PageMediaScript.PREFIX + JSONObject().put("type", "answer").put("token", token).put("answer", asked).put("value", value)

    private fun left(token: String, outcome: String, departure: Any? = null) =
        PageMediaScript.PREFIX + JSONObject().put("type", "left").put("token", token).put("outcome", outcome).apply { if (departure != null) put("departure", departure) }

    private fun undone(token: String, generation: Int, resumed: Int, refused: Int) =
        PageMediaScript.PREFIX + JSONObject().put("type", "undone").put("token", token).put("generation", generation).put("resumed", resumed).put("refused", refused)

    private class Bench(var keepsPlaying: Boolean = true) {
        var now = 1_000L
        val due = LinkedHashMap<PageMediaPublisher.Timer, Long>()
        val posted = ArrayList<Pair<String, JSONObject>>()
        val outcomes = ArrayList<String>()
        val page = PageMediaPublisher<String>(
            pageId = "page",
            isPrivate = false,
            clock = { now },
            wallClock = { now.toDouble() },
            timers = { timer, at -> if (at == null) due.remove(timer) else due[timer] = at },
            post = { reply, message -> posted += reply to JSONObject(message.removePrefix(PageMediaScript.PREFIX)); true },
            heardBy = { _, _ -> },
            emit = { if (it["name"] == PageMediaPublisher.WEB_VIDEO_EVENT) outcomes += it["outcome"] as String },
            keepsPlaying = { keepsPlaying },
        )

        fun hear(frame: String, data: String) = page.heard(data, frame, page.currentGeneration)

        fun advance(by: Long) {
            val end = now + by
            while (now < end) {
                now += 1
                for ((timer, at) in due.entries.toList()) if (now >= at && due[timer] == at) {
                    due.remove(timer)
                    page.fire(timer)
                }
            }
        }

        fun sent(name: String) = posted.filter { it.second.getString("name") == name }
    }

    @Test
    fun withKeepPlayingOnLeavingAsksOnlyThePlayingFrameToLeaveAndPausesNothing() {
        val bench = Bench(keepsPlaying = true)
        bench.hear("player", report("pppppppp"))
        bench.hear("ad", hello("aaaaaaaa"))
        bench.posted.clear()
        bench.page.leave(departure = 1, keepsPlaying = true)
        assertEquals(listOf("player" to "leave"), bench.posted.map { it.first to it.second.getString("name") })
        assertEquals("pppppppp", bench.posted.single().second.getString("token"))
        assertTrue(bench.posted.single().second.getLong("clock") > 0)
        assertTrue(bench.sent("depart").isEmpty())
    }

    @Test
    fun withKeepPlayingOffLeavingDepartsEveryKnownFrameAndCountsAPauseOncePerPage() {
        val bench = Bench(keepsPlaying = false)
        bench.hear("player", report("pppppppp"))
        bench.hear("second", report("ssssssss"))
        bench.hear("ad", hello("aaaaaaaa"))
        bench.posted.clear()
        bench.page.leave(departure = 7, keepsPlaying = false)
        val departs = bench.sent("depart")
        assertEquals(setOf("player", "second", "ad"), departs.map { it.first }.toSet())
        assertTrue(departs.all { it.second.getInt("stamp") == 7 && it.second.getInt("seconds") == 0 && it.second.getLong("clock") > 0 })
        val asked = departs.associate { it.first to it.second.getInt("answer") }
        bench.advance(50)
        bench.hear("player", answer("pppppppp", asked.getValue("player"), 1))
        bench.hear("second", answer("ssssssss", asked.getValue("second"), 2))
        bench.hear("ad", answer("aaaaaaaa", asked.getValue("ad"), 0))
        assertEquals(listOf("pausedOnLeaving"), bench.outcomes)
        bench.advance(1_000)
        assertEquals(listOf("pausedOnLeaving"), bench.outcomes)
    }

    @Test
    fun anAnswerThatNeverComesIsCountedLateAndItsFrameIsAskedToUndoOnReturn() {
        val bench = Bench(keepsPlaying = false)
        bench.hear("player", report("pppppppp"))
        bench.hear("slow", report("ssssssss"))
        bench.posted.clear()
        bench.page.leave(departure = 3, keepsPlaying = false)
        val asked = bench.sent("depart").associate { it.first to it.second.getInt("answer") }
        bench.hear("player", answer("pppppppp", asked.getValue("player"), 1))
        bench.advance(PageMediaAway.ANSWER_LIMIT_MS + 5)
        assertEquals(listOf("pausedOnLeaving", "answerLate"), bench.outcomes)
        bench.hear("slow", answer("ssssssss", asked.getValue("slow"), 1))
        assertEquals(listOf("pausedOnLeaving", "answerLate"), bench.outcomes)
        bench.posted.clear()
        bench.page.returned()
        val returned = bench.sent("returned").associate { it.first to it.second.getInt("stamp") }
        assertEquals(mapOf("player" to 0, "slow" to 3), returned)
        assertTrue(bench.sent("returned").all { it.second.getLong("clock") > 0 })
    }

    @Test
    fun anAnswerFromAnotherFrameOrAfterReturningCountsNothing() {
        val bench = Bench(keepsPlaying = false)
        bench.hear("player", report("pppppppp"))
        bench.hear("other", report("oooooooo"))
        bench.posted.clear()
        bench.page.leave(departure = 1, keepsPlaying = false)
        val asked = bench.sent("depart").associate { it.first to it.second.getInt("answer") }
        bench.hear("other", answer("oooooooo", asked.getValue("player"), 5))
        bench.page.returned()
        bench.hear("player", answer("pppppppp", asked.getValue("player"), 5))
        assertEquals(emptyList<String>(), bench.outcomes)
    }

    @Test
    fun aRefusedResumeCountsOnlyAfterALeaveAndOncePerFramePerDeparture() {
        val bench = Bench(keepsPlaying = true)
        bench.hear("player", report("pppppppp"))
        bench.hear("player", left("pppppppp", "refused", 1))
        assertEquals(emptyList<String>(), bench.outcomes)
        bench.page.leave(departure = 1, keepsPlaying = true)
        assertEquals(1, bench.sent("leave").single().second.getInt("stamp"))
        bench.hear("player", left("pppppppp", "held", 1))
        bench.hear("player", left("pppppppp", "refused", 1))
        bench.hear("player", left("pppppppp", "refused", 1))
        assertEquals(listOf("resumeRefused"), bench.outcomes)
        bench.page.returned()
        bench.page.leave(departure = 2, keepsPlaying = true)
        bench.hear("player", left("pppppppp", "refused", 2))
        assertEquals(listOf("resumeRefused", "resumeRefused"), bench.outcomes)
    }

    @Test
    fun aLateRefusalFromAnEarlierDepartureOrFromAnotherFrameWithTheSameTokenCountsNothing() {
        val bench = Bench(keepsPlaying = true)
        bench.hear("player", report("pppppppp"))
        bench.page.leave(departure = 1, keepsPlaying = true)
        bench.page.returned()
        bench.page.leave(departure = 2, keepsPlaying = true)
        for (stale in listOf<Any?>(1, null, 0, -2, "2", 2.5, 1.9999999, 3, 1e300)) bench.hear("player", left("pppppppp", "refused", stale))
        bench.hear("impostor", left("pppppppp", "refused", 2))
        assertEquals(emptyList<String>(), bench.outcomes)
        bench.hear("player", left("pppppppp", "refused", 2))
        assertEquals(listOf("resumeRefused"), bench.outcomes)
    }

    @Test
    fun anUndoneDepartureCountsOnlyForTheGenerationNativeAskedToUndoOnce() {
        val bench = Bench(keepsPlaying = false)
        bench.hear("player", report("pppppppp"))
        bench.hear("player", undone("pppppppp", Int.MAX_VALUE, 1, 1))
        bench.hear("player", undone("pppppppp", 4, 1, 1))
        assertEquals(emptyList<String>(), bench.outcomes)
        bench.page.leave(departure = 4, keepsPlaying = false)
        bench.advance(PageMediaAway.ANSWER_LIMIT_MS + 5)
        bench.page.returned()
        assertEquals(4, bench.sent("returned").single().second.getInt("stamp"))
        bench.hear("player", undone("pppppppp", 3, 1, 1))
        bench.hear("player", undone("pppppppp", 4, 1, 1))
        bench.hear("player", undone("pppppppp", 4, 1, 1))
        assertEquals(listOf("answerLate", "departureUndone", "departureUndoRefused"), bench.outcomes)
    }

    @Test
    fun aFrameThatAnsweredInTimeIsNeverAskedToUndoSoItsUndoneCountsNothing() {
        val bench = Bench(keepsPlaying = false)
        bench.hear("player", report("pppppppp"))
        bench.page.leave(departure = 2, keepsPlaying = false)
        val asked = bench.sent("depart").single().second.getInt("answer")
        bench.hear("player", answer("pppppppp", asked, 1))
        bench.page.returned()
        bench.hear("player", undone("pppppppp", 2, 1, 0))
        assertEquals(listOf("pausedOnLeaving"), bench.outcomes)
    }

    @Test
    fun aDocumentChangeForgetsWhatWasAskedAndCounted() {
        val bench = Bench(keepsPlaying = true)
        bench.hear("player", report("pppppppp"))
        bench.page.leave(departure = 1, keepsPlaying = true)
        bench.page.ended()
        bench.hear("player", report("pppppppp"))
        bench.hear("player", left("pppppppp", "refused", 1))
        assertEquals(emptyList<String>(), bench.outcomes)
    }

    @Test
    fun aFrameThatDisagreesWithTheSettingIsToldAndAHelloIsSynced() {
        val bench = Bench(keepsPlaying = true)
        bench.hear("player", hello("pppppppp", keepsPlaying = false))
        assertEquals(listOf("sync", "keepPlaying"), bench.posted.map { it.second.getString("name") })
        assertEquals(1, bench.sent("keepPlaying").single().second.getInt("seconds"))
        bench.posted.clear()
        bench.hear("player", report("pppppppp", keepsPlaying = true))
        assertTrue(bench.posted.isEmpty())
        bench.page.settingChanged(false)
        assertEquals(listOf("player" to 0), bench.sent("keepPlaying").map { it.first to it.second.getInt("seconds") })
    }

    @Test
    fun anUndoneCountsOnlyFromTheFrameNativeAskedNotFromAnotherThatLaterHoldsItsToken() {
        val bench = Bench(keepsPlaying = false)
        bench.hear("player", report("pppppppp"))
        bench.page.leave(departure = 4, keepsPlaying = false)
        bench.advance(PageMediaAway.ANSWER_LIMIT_MS + 5)
        bench.page.returned()
        bench.hear("player", PageMediaScript.PREFIX + JSONObject().put("type", "gone").put("token", "pppppppp"))
        bench.hear("adopter", report("pppppppp"))
        bench.hear("adopter", undone("pppppppp", 4, 1, 1))
        assertEquals(listOf("answerLate"), bench.outcomes)
    }

    @Test
    fun aNewDocumentResetsTheRecordsButTheListenersGenerationStillHearsItWhileTeardownSilencesIt() {
        val bench = Bench(keepsPlaying = true)
        val listening = bench.page.currentGeneration
        bench.page.heard(report("pppppppp"), "player", listening)
        bench.page.documentChanged()
        assertEquals(listening, bench.page.currentGeneration)
        assertTrue(bench.page.heard(report("nnnnnnnn"), "player", listening))
        assertTrue(bench.page.command("pause", null))
        bench.page.ended()
        bench.posted.clear()
        bench.page.heard(report("qqqqqqqq"), "player", listening)
        assertEquals(false, bench.page.command("pause", null))
    }

    @Test
    fun aCommandForTheShownFrameReachesThatFrameEvenWhenAnotherFrameUsesTheSamePlaybackNumber() {
        val bench = Bench(keepsPlaying = true)
        fun numbered(token: String, state: String) = PageMediaScript.PREFIX + JSONObject(report(token, state).removePrefix(PageMediaScript.PREFIX)).put("playback", 1)
        bench.hear("a", numbered("aaaaaaaa", "paused"))
        bench.hear("b", numbered("bbbbbbbb", "playing"))
        assertTrue(bench.page.command("skip", 15.0, 1, "aaaaaaaa"))
        assertEquals("a", bench.sent("skip").single().first)
        assertEquals(false, bench.page.command("skip", 15.0, 1, "cccccccc"))
    }

    @Test
    fun aMessageNamingAnotherFramesTokenIsIgnored() {
        val bench = Bench(keepsPlaying = false)
        bench.hear("player", report("pppppppp"))
        bench.hear("intruder", hello("iiiiiiii"))
        bench.hear("intruder", left("pppppppp", "refused"))
        bench.hear("intruder", undone("pppppppp", 9, 1, 1))
        assertEquals(emptyList<String>(), bench.outcomes)
    }

    @Test
    fun anEndedPageForgetsItsDeparture() {
        val bench = Bench(keepsPlaying = false)
        bench.hear("player", report("pppppppp"))
        bench.page.leave(departure = 1, keepsPlaying = false)
        bench.page.ended()
        assertTrue(bench.due.isEmpty())
        bench.posted.clear()
        bench.page.returned()
        assertTrue(bench.posted.isEmpty())
    }
}
