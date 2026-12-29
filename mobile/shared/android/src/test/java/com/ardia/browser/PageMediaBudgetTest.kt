package com.ardia.browser

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PageMediaBudgetTest {
    private fun perSecond(times: List<Long>): Int = times.maxOfOrNull { start -> times.count { it in start until start + 1_000 } } ?: 0

    @Test
    fun aMediaFrameIsTakenAtMostItsBudgetInAnySecondAndRecoversAsTheSecondPasses() {
        val budget = PageMediaBudget<String>({ it == "player" }, perMediaFrame = 3, sharedByIdleFrames = 2)
        assertTrue(budget.allows("player", false, 0))
        assertTrue(budget.allows("player", false, 10))
        assertTrue(budget.allows("player", false, 20))
        assertFalse(budget.allows("player", false, 30))
        assertEquals(1_000L, budget.freeAt("player", 30))
        assertFalse(budget.allows("player", false, 999))
        assertTrue(budget.allows("player", false, 1_000))
        assertFalse(budget.allows("player", false, 1_001))
        assertTrue(budget.allows("player", false, 1_010))
    }

    @Test
    fun idleFramesShareOneBudgetThatNeverTouchesAMediaFrames() {
        val budget = PageMediaBudget<String>({ it == "player" }, perMediaFrame = 3, sharedByIdleFrames = 2)
        assertTrue(budget.allows("ad1", false, 0))
        assertTrue(budget.allows("ad2", false, 0))
        assertFalse(budget.allows("ad3", false, 0))
        assertFalse(budget.allows("ad1", false, 1))
        assertTrue(budget.allows("player", false, 1))
        assertTrue(budget.allows("player", false, 2))
        assertTrue(budget.allows("player", false, 3))
    }

    @Test
    fun framesTakingAndLeavingMediaNeverRaiseTheWorstCase() {
        val holding = HashSet<String>()
        val budget = PageMediaBudget<String>({ it in holding })
        val taken = ArrayList<Long>()
        var next = 0
        for (now in 0L until 5_000L) {
            if (now % 50 == 0L) {
                holding.clear()
                repeat(PageMediaFrames.REPORTING_FRAMES) { holding += "frame${next++}" }
            }
            for (sender in holding.toList() + List(5) { "idle$it" }) if (budget.allows(sender, false, now)) taken += now
        }
        assertTrue("${perSecond(taken)} in a second", perSecond(taken) <= PageMediaBudget.MOST_PER_SECOND)
    }

    @Test
    fun hellosNeverUseTheAllowanceForFirstReports() {
        val budget = PageMediaBudget<String>({ false }, sharedByIdleFrames = 2, firstReports = 1)
        assertTrue(budget.allows("ad1", false, 0))
        assertTrue(budget.allows("ad2", false, 0))
        assertFalse(budget.allows("ad3", false, 0))
        assertTrue(budget.allows("player", true, 0))
        assertFalse(budget.allows("other", true, 1))
    }

    @Test
    fun anAskedFrameIsHeardOnceThroughItsTicketAndAsksAreBounded() {
        val budget = PageMediaBudget<String>({ false }, firstReports = 1, askedReplies = 2)
        assertTrue(budget.allows("flood", true, 0))
        assertFalse(budget.allows("player", true, 1))
        assertTrue(budget.ask("player", 2))
        assertTrue(budget.ask("second", 2))
        assertFalse(budget.ask("third", 2))
        assertEquals(1_002L, budget.askFreeAt(3))
        assertFalse(budget.allows("flood", true, 3))
        assertTrue(budget.allows("player", true, 4))
        assertFalse(budget.allows("player", true, 5))
        assertTrue(budget.allows("flood", true, 1_003))
        assertFalse(budget.allows("second", true, 1_003))
    }

    @Test
    fun aFirstReportIsToldFromAHelloByAShortPeek() {
        assertEquals("pppppppp", PageMediaMessage.firstReportToken(PageMediaScript.PREFIX + """{"type":"media","token":"pppppppp","state":"playing"}"""))
        assertEquals(null, PageMediaMessage.firstReportToken(PageMediaScript.PREFIX + """{"type":"hello","token":"pppppppp"}"""))
        assertEquals(null, PageMediaMessage.firstReportToken(PageMediaScript.PREFIX + """{"type": "media","token":"pppppppp"}"""))
        assertEquals(null, PageMediaMessage.firstReportToken(PageMediaScript.PREFIX + """{"type":"media","token":"PPPPPPPP"}"""))
        assertEquals(null, PageMediaMessage.firstReportToken(PageMediaScript.PREFIX + """{"type":"media","token":"abc"}"""))
        assertEquals(null, PageMediaMessage.firstReportToken(PageMediaScript.PREFIX + """{"type":"media","token":"abcdefghijklmnopq"}"""))
        assertEquals("abcdefghijklmnop", PageMediaMessage.firstReportToken(PageMediaScript.PREFIX + """{"type":"media","token":"abcdefghijklmnop"}"""))
        assertEquals(null, PageMediaMessage.firstReportToken(PageMediaScript.PREFIX + """{"type":"media","token":"""" + "a".repeat(16_000)))
    }
}
