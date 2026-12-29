package com.ardia.browser

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PageMediaKeeperTest {
    private fun playing(startedAt: Long, video: Boolean = true) = PageMediaKeeper.Claim(playing = true, hasVideo = video, startedAt = startedAt, pausedAt = null)

    private fun paused(at: Long) = PageMediaKeeper.Claim(playing = false, hasVideo = true, startedAt = 0, pausedAt = at)

    @Test
    fun aPagesClaimAloneKeepsItForAMinuteAndOnlyTheNewestTwoPlayingAreKept() {
        val keeper = PageMediaKeeper()
        for (index in 0 until 7) keeper.claim("t$index", playing(startedAt = index.toLong()), now = 0)
        val kept = keeper.kept(0)
        assertEquals(setOf("t6", "t5"), kept.firm)
        assertEquals(setOf("t6"), kept.underPressure)
        assertEquals(setOf("t6", "t5"), keeper.kept(PageMediaKeeper.CLAIM_LIFETIME_MS - 1).firm)
        assertEquals(emptySet<String>(), keeper.kept(PageMediaKeeper.CLAIM_LIFETIME_MS).firm)
        assertFalse(keeper.parks("t6", PageMediaKeeper.CLAIM_LIFETIME_MS))
        keeper.claim("t6", playing(startedAt = 6), now = 50_000)
        assertEquals(setOf("t6"), keeper.kept(PageMediaKeeper.CLAIM_LIFETIME_MS).firm)
    }

    @Test
    fun theNewestPlayingPageIsAskedToRenewItsClaimBeforeItLapses() {
        val keeper = PageMediaKeeper()
        keeper.claim("music", playing(startedAt = 0, video = false), now = 0)
        assertEquals(emptyList<String>(), keeper.refreshDue(PageMediaKeeper.REFRESH_MS - 1))
        assertEquals(listOf("music"), keeper.refreshDue(PageMediaKeeper.REFRESH_MS))
        keeper.refreshed("music", PageMediaKeeper.REFRESH_MS)
        assertEquals(emptyList<String>(), keeper.refreshDue(PageMediaKeeper.REFRESH_MS + 1))
        assertEquals(PageMediaKeeper.REFRESH_MS * 2, keeper.nextCheckAt(PageMediaKeeper.REFRESH_MS + 1))
    }

    @Test
    fun pausedPagesAreKeptTenMinutesAndTheCheckIsDueWhenTheyLapse() {
        val keeper = PageMediaKeeper()
        keeper.claim("a", paused(at = 0).copy(hasVideo = false), now = 0)
        keeper.claim("b", paused(at = 10).copy(hasVideo = false), now = 10)
        keeper.claim("c", paused(at = 20).copy(hasVideo = false), now = 20)
        assertEquals(setOf("b", "c"), keeper.kept(20).whileMemoryAllows)
        assertEquals(10 + PageMediaKeeper.PAUSED_FOR_MS, keeper.nextCheckAt(20))
        assertEquals(setOf("c"), keeper.kept(10 + PageMediaKeeper.PAUSED_FOR_MS).whileMemoryAllows)
        assertNull(keeper.nextCheckAt(20 + PageMediaKeeper.PAUSED_FOR_MS))
    }

    @Test
    fun aPlayParksItsPageOnlyUntilTheConfirmationDeadlineOrARefusal() {
        val keeper = PageMediaKeeper()
        keeper.claim("video", paused(at = 0), now = 0)
        assertFalse(keeper.parks("video", 100))
        keeper.playAsked("video", 100)
        assertTrue(keeper.parks("video", 100 + PageMediaKeeper.PLAY_CONFIRM_MS - 1))
        assertEquals(100 + PageMediaKeeper.PLAY_CONFIRM_MS, keeper.nextCheckAt(101))
        assertFalse(keeper.parks("video", 100 + PageMediaKeeper.PLAY_CONFIRM_MS))
        keeper.playAsked("video", 200)
        keeper.playRefused("video")
        assertFalse(keeper.parks("video", 201))
        keeper.playAsked("video", 300)
        keeper.claim("video", playing(startedAt = 310), now = 310)
        assertTrue(keeper.parks("video", 310 + PageMediaKeeper.PLAY_CONFIRM_MS))
    }
}
