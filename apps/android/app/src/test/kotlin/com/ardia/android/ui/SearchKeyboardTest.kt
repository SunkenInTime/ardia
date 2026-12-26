package com.ardia.android.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SearchKeyboardTest {
    private enum class Event { SearchOpens, SearchCloses, KeyboardOpens, KeyboardCloses, HalfASecondPasses }

    private data class Walk(
        val keyboard: SearchKeyboard = SearchKeyboard(),
        val up: Boolean = false,
        val searchOpen: Boolean = false,
        val fromSearch: Boolean = true,
        val waiting: Boolean = true,
    ) {
        fun leftOnceDown(): Walk = if (waiting && !up) copy(keyboard = keyboard.left(), fromSearch = false, waiting = false) else this
    }

    private fun Walk.after(event: Event): Walk = when (event) {
        Event.SearchOpens -> copy(keyboard = keyboard.searchIs(true), searchOpen = true, fromSearch = true, waiting = false)
        Event.SearchCloses -> if (searchOpen) copy(keyboard = keyboard.searchIs(false), searchOpen = false, waiting = true).leftOnceDown() else this
        Event.KeyboardOpens -> copy(up = true)
        Event.KeyboardCloses -> copy(up = false).leftOnceDown()
        Event.HalfASecondPasses -> if (waiting) copy(keyboard = keyboard.left(), fromSearch = false, waiting = false) else this
    }

    @Test
    fun noOrderOfEventsLetsSearchsKeyboardMoveThePageOrHidesAPageFieldBehindIts() {
        val seen = mutableSetOf(Walk(), Walk(up = true))
        var frontier = seen.toList()
        while (frontier.isNotEmpty()) {
            frontier = frontier.flatMap { walk -> Event.entries.map { walk.after(it) } }.filter(seen::add)
        }
        for (walk in seen) {
            val room = walk.keyboard.pageMakesRoomFor(if (walk.up) HEIGHT else 0)
            assertEquals("$walk", walk.up && !walk.searchOpen && !walk.fromSearch, room)
            assertFalse("$walk", room && walk.searchOpen)
            val later = walk.after(Event.SearchCloses).after(Event.HalfASecondPasses).after(Event.KeyboardOpens)
            assertTrue("a page field stays hidden after $walk", later.keyboard.pageMakesRoomFor(HEIGHT))
        }
        assertEquals("search open, leaving or gone, each with the keyboard up or down", 6, seen.size)
    }

    @Test
    fun aLateAnswerFromAnOlderSearchDoesNotReleaseTheNextOne() {
        val reopened = SearchKeyboard().left().searchIs(true).searchIs(false).searchIs(true)
        assertEquals(reopened, reopened.left())
        assertFalse(reopened.left().searchIs(false).pageMakesRoomFor(HEIGHT))
    }

    private companion object {
        const val HEIGHT = 900
    }
}
