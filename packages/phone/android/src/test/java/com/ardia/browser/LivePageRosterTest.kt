package com.ardia.browser

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class LivePageRosterTest {
    private class FakePage : DiscardablePage {
        override var isLive = false
        var madeLive = 0
        var discarded = 0

        override fun makeLive() {
            isLive = true
            madeLive += 1
        }

        override fun discard() {
            isLive = false
            discarded += 1
        }
    }

    private fun roster(limit: Int, count: Int): Pair<LivePageRoster<FakePage>, List<FakePage>> {
        val roster = LivePageRoster<FakePage>(limit)
        val pages = List(count) { FakePage().also { page -> roster.register(page, "t$it") } }
        return roster to pages
    }

    @Test
    fun pagesKeptForTheirMediaAreBoundedAndLeaveWhenTheirClaimLapses() {
        var now = 0L
        val keeper = PageMediaKeeper()
        val roster = LivePageRoster<FakePage>(6) { keeper.kept(now) }
        val pages = List(12) { FakePage().also { page -> roster.register(page, "t$it") } }
        for (index in 0 until 8) {
            roster.activate("t$index")
            keeper.claim("t$index", PageMediaKeeper.Claim(playing = true, hasVideo = true, startedAt = index.toLong(), pausedAt = null), now)
        }
        for (index in 8 until 12) roster.activate("t$index")
        assertEquals(6, roster.liveIds.size)
        assertTrue(pages[6].isLive)
        assertTrue(pages[7].isLive)
        assertFalse(pages[0].isLive)
        roster.discardAll(except = "t11")
        assertEquals(listOf("t7", "t11"), roster.liveIds)
        assertEquals(1, pages[6].discarded)
        now = PageMediaKeeper.CLAIM_LIFETIME_MS
        roster.discardAll(except = "t11")
        assertEquals(listOf("t11"), roster.liveIds)
    }

    @Test
    fun aPausedPageKeptPastTheLimitIsDroppedWhenItsTenMinutesEndWithoutATabChange() {
        var now = 0L
        val keeper = PageMediaKeeper()
        val roster = LivePageRoster<FakePage>(2) { keeper.kept(now) }
        val pages = List(3) { FakePage().also { page -> roster.register(page, "t$it") } }
        keeper.claim("t0", PageMediaKeeper.Claim(playing = false, hasVideo = false, startedAt = 0, pausedAt = 0), now)
        keeper.claim("t1", PageMediaKeeper.Claim(playing = false, hasVideo = false, startedAt = 0, pausedAt = 10), now)
        for (index in 0 until 3) roster.activate("t$index")
        assertEquals(listOf("t0", "t1", "t2"), roster.liveIds)
        now = keeper.nextCheckAt(now)!!
        assertEquals(PageMediaKeeper.PAUSED_FOR_MS, now)
        roster.retrim()
        assertEquals(listOf("t1", "t2"), roster.liveIds)
        assertEquals(1, pages[0].discarded)
        assertEquals(10 + PageMediaKeeper.PAUSED_FOR_MS, keeper.nextCheckAt(now))
    }

    @Test
    fun registeringDoesNotMakeAPageLive() {
        val (roster, pages) = roster(limit = 2, count = 3)
        assertTrue(pages.none { it.isLive })
        assertTrue(roster.liveIds.isEmpty())
    }

    @Test
    fun primingMakesAPageLiveWithoutReplacingTheMostRecentPage() {
        val (roster, pages) = roster(limit = 2, count = 3)
        roster.activate("t0")
        roster.activate("t1")
        roster.prime("t2")
        assertEquals(listOf("t2", "t1"), roster.liveIds)
        assertEquals("t1", roster.mostRecent)
        roster.activate("t2")
        assertEquals("t2", roster.mostRecent)
        assertEquals(1, pages[2].madeLive)
    }

    @Test
    fun pagesOpenedInTheBackgroundNeverUnloadThePageOnScreen() {
        val (roster, pages) = roster(limit = 6, count = 12)
        roster.activate("t0")
        for (index in 1 until 12) roster.prime("t$index")
        assertEquals(0, pages[0].discarded)
        assertEquals("t0", roster.mostRecent)
        assertEquals(6, roster.liveIds.size)
        roster.discardAll(except = roster.mostRecent)
        assertEquals(listOf("t0"), roster.liveIds)
        assertEquals(0, pages[0].discarded)
    }

    @Test
    fun aBackgroundPageWaitsUnloadedWhenEveryLivePageIsHeld() {
        val media = setOf("t0", "t1", "t2", "t3")
        val roster = LivePageRoster<FakePage>(6) { PageMediaKeeper.Kept.NONE.alsoKeeping(media + "behind") }
        val pages = (media + "behind" + "peek" + "new").associateWith { id -> FakePage().also { roster.register(it, id) } }
        for (id in media + "behind" + "peek") roster.activate(id)
        roster.prime("new")
        assertEquals(0, pages.getValue("new").madeLive)
        assertTrue(pages.filterKeys { it != "new" }.values.all { it.isLive })
        roster.activate("new")
        assertTrue(pages.getValue("new").isLive)
    }

    @Test
    fun fourMediaPagesAndABackgroundTabNeverUnloadAnOpenPeekOrItsSourceWhicheverWasUsedLast() {
        val media = listOf("m1", "m2", "m3", "m4")
        for (last in listOf("source", "peek")) {
            val roster = LivePageRoster<FakePage>(6) { PageMediaKeeper.Kept(media.toSet(), emptySet(), setOf("m4")).alsoKeeping(setOf("source", "peek")) }
            val pages = (media + "source" + "peek" + "new").associateWith { id -> FakePage().also { roster.register(it, id) } }
            for (id in media + "source" + "peek" + last) roster.activate(id)
            roster.prime("new")
            roster.discardAll(except = roster.mostRecent)
            for (id in listOf("source", "peek")) assertEquals("$id, $last used last", 0, pages.getValue(id).discarded)
        }
    }

    @Test
    fun activatingPastTheLimitDropsTheLeastRecentPage() {
        val (roster, pages) = roster(limit = 2, count = 3)
        roster.activate("t0")
        roster.activate("t1")
        roster.activate("t2")
        assertEquals(listOf("t1", "t2"), roster.liveIds)
        assertFalse(pages[0].isLive)
        assertEquals(1, pages[0].discarded)
    }

    @Test
    fun reactivatingKeepsAPageAndRefreshesItsRecency() {
        val (roster, pages) = roster(limit = 2, count = 3)
        roster.activate("t0")
        roster.activate("t1")
        roster.activate("t0")
        roster.activate("t2")
        assertEquals(listOf("t0", "t2"), roster.liveIds)
        assertEquals(1, pages[0].madeLive)
        assertEquals(1, pages[1].discarded)
    }

    @Test
    fun aDroppedPageComesBackLiveWhenActivated() {
        val (roster, pages) = roster(limit = 1, count = 2)
        roster.activate("t0")
        roster.activate("t1")
        roster.activate("t0")
        assertTrue(pages[0].isLive)
        assertEquals(2, pages[0].madeLive)
        assertEquals(listOf("t0"), roster.liveIds)
    }

    @Test
    fun removingDiscardsAndForgetsThePage() {
        val (roster, pages) = roster(limit = 3, count = 2)
        roster.activate("t0")
        assertTrue(roster.remove("t0") === pages[0])
        assertFalse(pages[0].isLive)
        assertNull(roster.page("t0"))
        assertNull(roster.remove("t0"))
    }

    @Test
    fun discardAllKeepsOnlyTheChosenPage() {
        val (roster, pages) = roster(limit = 5, count = 3)
        pages.indices.forEach { roster.activate("t$it") }
        roster.discardAll(except = "t1")
        assertEquals(listOf("t1"), roster.liveIds)
        assertEquals("t1", roster.mostRecent)
        assertTrue(roster.page("t0") === pages[0])
        assertFalse(pages[2].isLive)
    }

    @Test
    fun aLimitBelowOneStillKeepsTheActivePage() {
        val (roster, pages) = roster(limit = 0, count = 2)
        roster.activate("t0")
        roster.activate("t1")
        assertEquals(1, roster.limit)
        assertTrue(pages[1].isLive)
        assertFalse(pages[0].isLive)
    }

    @Test
    fun aRenamedPageStaysLoadedAndKeepsItsPlaceInLine() {
        val (roster, pages) = roster(limit = 2, count = 3)
        roster.activate("t0")
        roster.activate("t1")
        assertTrue(roster.rename("t0", "new"))
        assertTrue(roster.page("new") === pages[0])
        assertNull(roster.page("t0"))
        assertEquals(listOf("new", "t1"), roster.liveIds)
        assertEquals(1, pages[0].madeLive)
        assertEquals(0, pages[0].discarded)
        roster.activate("t2")
        assertEquals(listOf("t1", "t2"), roster.liveIds)
    }

    @Test
    fun aPageNeverTakesTheNameOfAnotherPage() {
        val (roster, pages) = roster(limit = 2, count = 2)
        roster.activate("t0")
        assertFalse(roster.rename("t0", "t1"))
        assertFalse(roster.rename("missing", "new"))
        assertTrue(roster.page("t0") === pages[0])
        assertTrue(roster.page("t1") === pages[1])
        assertEquals(listOf("t0"), roster.liveIds)
    }
}
