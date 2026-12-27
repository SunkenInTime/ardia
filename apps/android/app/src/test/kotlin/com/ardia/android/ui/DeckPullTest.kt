package com.ardia.android.ui

import androidx.compose.ui.hapticfeedback.HapticFeedback
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import com.ardia.mobile.Tab
import com.ardia.mobile.TabOrigin
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

internal val pulledPlace = DeckPlace(
    Tab(
        id = "t1", url = "https://example.com/", title = "Example", faviconUrl = null, themeColor = null, snapshotFile = null, isPrivate = false,
        pinnedKey = null, position = 0.0, createdMs = 0L, lastActiveMs = 0L, origin = TabOrigin.TYPED, archivedAtMs = null, spaceId = null,
        receivedKey = null, receivedFromDevice = null,
    ),
    DeckRect(0f, 0f, 1000f, 2000f), DeckRect(150f, 300f, 700f, 1400f), 24f, 10f,
)

class DeckPullTest {
    private val place = pulledPlace
    private val tile = DeckRect(24f, 500f, 460f, 900f)
    private val transition = DeckTransitionController().apply { placeOfPulledPage = { place } }
    private val felt = mutableListOf<HapticFeedbackType>()
    private val haptics = object : HapticFeedback {
        override fun performHapticFeedback(hapticFeedbackType: HapticFeedbackType) {
            felt += hapticFeedbackType
        }
    }
    private val pictures = mutableListOf<() -> Unit>()
    private var opened = 0
    private val pull = DeckPull(transition, density = 2f, haptics, preparePicture = { pictures += it }, openDeck = { opened += 1 })

    private fun pictureIsReady() = pictures.removeAt(0)()

    @Test
    fun thePageFollowsTheFingerBothWays() {
        pull.begin()
        pull.by(100f)
        assertNull("nothing moves before the page has its picture", transition.active)
        pictureIsReady()
        assertEquals(DeckTransitionPhase.PullingDeck, transition.active?.phase)
        assertTrue(transition.keepDeckVisible && transition.isHandling("t1"))
        assertEquals("t1", transition.hiddenTabId)
        assertEquals(100f / 680f, transition.pullProgress, 0.001f)
        pull.by(5_000f)
        assertEquals(1f, transition.pullProgress, 0f)
        pull.by(-5_060f)
        assertEquals(40f / 680f, transition.pullProgress, 0.001f)
        pull.by(-90f)
        assertEquals(0f, transition.pullProgress, 0f)
    }

    @Test
    fun lettingGoOpensTheTabsPastTheSameDistanceAsBefore() {
        for ((travel, opens) in listOf(71f to false, 72f to false, 73f to true)) {
            opened = 0
            pull.begin()
            pictureIsReady()
            pull.by(travel)
            pull.end()
            assertEquals("$travel px", if (opens) 1 else 0, opened)
            assertEquals(if (opens) DeckTransitionPhase.PullingDeck else DeckTransitionPhase.ReturningToPage, transition.active?.phase)
            transition.cancel()
        }
    }

    @Test
    fun theTabsOpenFromWhereThePageWasLetGo() {
        pull.begin()
        pictureIsReady()
        pull.by(200f)
        pull.end()
        transition.prepareEnterDeck(place.tab, place.pageFrame, place.cardFrame, place.cardCornerDp, place.cardElevationDp)
        assertTrue(transition.isEnteringDeck)
        assertFalse(transition.isPulled)
    }

    @Test
    fun itVibratesWheneverLettingGoWouldDoSomethingElse() {
        pull.begin()
        pull.by(70f)
        assertEquals(emptyList<HapticFeedbackType>(), felt)
        pull.by(10f)
        pull.by(200f)
        assertEquals(listOf(HapticFeedbackType.GestureThresholdActivate), felt)
        pull.by(-240f)
        assertEquals(listOf(HapticFeedbackType.GestureThresholdActivate, HapticFeedbackType.SegmentFrequentTick), felt)
        pull.end()
        assertEquals(0, opened)
    }

    @Test
    fun aPictureThatComesTooLateMovesNothing() {
        pull.begin()
        pull.by(20f)
        pull.end()
        pictureIsReady()
        assertNull(transition.active)
        pull.begin()
        pull.cancel()
        pull.begin()
        pictureIsReady()
        assertNull("the picture of an earlier swipe", transition.active)
        pictureIsReady()
        assertEquals(DeckTransitionPhase.PullingDeck, transition.active?.phase)
    }

    @Test
    fun withReduceMotionNothingMovesAndTheTabsStillOpen() {
        transition.placeOfPulledPage = { null }
        pull.begin()
        assertEquals("no picture is taken that nothing shows", 0, pictures.size)
        pull.by(80f)
        assertNull(transition.active)
        assertEquals(listOf(HapticFeedbackType.GestureThresholdActivate), felt)
        pull.end()
        assertEquals(1, opened)
    }

    @Test
    fun anInterruptedSwipeGivesThePageBack() {
        pull.begin()
        pictureIsReady()
        pull.by(300f)
        pull.cancel()
        pull.end()
        assertEquals(0, opened)
        assertEquals(DeckTransitionPhase.ReturningToPage, transition.active?.phase)
        assertTrue(transition.keepDeckVisible)
        transition.finish(requireNotNull(transition.active).serial)
        assertFalse(transition.keepDeckVisible)
    }

    private enum class Happens { TOUCHES, MOVES_FAR, MOVES_BACK, LETS_GO, IS_INTERRUPTED, FIRST_PICTURE, LAST_PICTURE, IS_DRAWN, ANIMATION_ENDS, OTHER_PAGE, BACK_FROM_TABS, TILE_IS_PLACED }

    private inner class Phone {
        val transition = DeckTransitionController().apply { placeOfPulledPage = { place } }
        val waiting = mutableListOf<Pair<Int, () -> Unit>>()
        var inTabs = false
        var touching = false
        var far = false
        var swipe = 0
        var tilePlaced = false
        val pull = DeckPull(transition, density = 2f, haptics, preparePicture = { waiting += swipe to it }, openDeck = { assertTrue("the tabs open only past the point", far); inTabs = true })

        fun can(what: Happens): Boolean = when (what) {
            Happens.TOUCHES -> !touching && !inTabs && waiting.size < 2
            Happens.MOVES_FAR -> touching && !far
            Happens.MOVES_BACK -> touching && far
            Happens.LETS_GO, Happens.IS_INTERRUPTED -> touching
            Happens.FIRST_PICTURE -> waiting.isNotEmpty()
            Happens.LAST_PICTURE -> waiting.size > 1
            Happens.IS_DRAWN -> inTabs && transition.isPulled
            Happens.ANIMATION_ENDS -> transition.active?.phase.let { it == DeckTransitionPhase.ReturningToPage || it == DeckTransitionPhase.EnteringDeck }
            Happens.OTHER_PAGE -> !touching && !inTabs && transition.active != null
            Happens.BACK_FROM_TABS -> inTabs && !transition.isPulled
            Happens.TILE_IS_PLACED -> transition.active != null && !tilePlaced
        }

        fun does(what: Happens) {
            when (what) {
                Happens.TOUCHES -> {
                    swipe += 1
                    touching = true
                    far = false
                    pull.begin()
                }
                Happens.MOVES_FAR -> { pull.by(200f); far = true }
                Happens.MOVES_BACK -> { pull.by(-200f); far = false }
                Happens.LETS_GO -> { touching = false; pull.end() }
                Happens.IS_INTERRUPTED -> { touching = false; pull.cancel() }
                Happens.FIRST_PICTURE -> waiting.removeAt(0).second()
                Happens.LAST_PICTURE -> waiting.removeAt(waiting.lastIndex).second()
                Happens.IS_DRAWN -> transition.prepareEnterDeck(place.tab, place.pageFrame, place.cardFrame, place.cardCornerDp, place.cardElevationDp)
                Happens.ANIMATION_ENDS -> transition.finish(requireNotNull(transition.active).serial)
                Happens.OTHER_PAGE -> transition.cancel()
                Happens.BACK_FROM_TABS -> { inTabs = false; transition.cancel() }
                Happens.TILE_IS_PLACED -> { tilePlaced = true; transition.retargetCard("t1", tile, 15f) }
            }
            if (!inTabs && transition.active == null) tilePlaced = false
        }

        fun looks() = listOf(inTabs, touching, far, transition.active?.phase, waiting.map { it.first == swipe }, tilePlaced)
    }

    private fun after(path: List<Happens>) = Phone().also { phone -> path.forEach(phone::does) }

    @Test
    fun noOrderOfEventsLeavesThePageHalfway() {
        val seen = mutableMapOf(Phone().looks() to emptyList<Happens>())
        val next = ArrayDeque(listOf(emptyList<Happens>()))
        val phases = mutableSetOf<DeckTransitionPhase?>()
        while (next.isNotEmpty()) {
            val path = next.removeFirst()
            for (what in Happens.entries) {
                val phone = after(path)
                if (!phone.can(what)) continue
                val had = phone.transition.active?.phase
                val itsPicture = when (what) {
                    Happens.FIRST_PICTURE -> phone.waiting.first().first == phone.swipe
                    Happens.LAST_PICTURE -> phone.waiting.last().first == phone.swipe
                    else -> false
                }
                phone.does(what)
                val now = phone.transition.active?.phase
                val case = "${path + what}"
                phases += now
                if (!phone.touching && !phone.inTabs) assertFalse("$case leaves the page in the finger's place", now == DeckTransitionPhase.PullingDeck)
                phone.transition.active?.let { assertEquals("$case sends the page past its place in the grid", if (phone.tilePlaced) tile else place.cardFrame, it.pose.cardFrame) }
                if (what == Happens.LETS_GO) assertEquals(case, phone.far, phone.inTabs)
                if (now == DeckTransitionPhase.PullingDeck && had != now) assertTrue("$case moves the page without a picture", what == Happens.FIRST_PICTURE || what == Happens.LAST_PICTURE || had == DeckTransitionPhase.ReturningToPage)
                if (what == Happens.TOUCHES && had == DeckTransitionPhase.ReturningToPage) assertEquals("$case lets the page slip", DeckTransitionPhase.PullingDeck, now)
                if (phone.touching && itsPicture) assertEquals("$case ignores the swipe", DeckTransitionPhase.PullingDeck, now)
                if (seen.putIfAbsent(phone.looks(), path + what) == null) next += path + what
            }
        }
        for (path in seen.values) {
            val phone = after(path)
            if (phone.touching) phone.does(Happens.IS_INTERRUPTED)
            while (phone.waiting.isNotEmpty()) phone.does(Happens.FIRST_PICTURE)
            if (phone.can(Happens.IS_DRAWN)) phone.does(Happens.IS_DRAWN)
            if (phone.can(Happens.ANIMATION_ENDS)) phone.does(Happens.ANIMATION_ENDS)
            assertNull("$path never comes to rest", phone.transition.active)
        }
        assertEquals(setOf(null, DeckTransitionPhase.PullingDeck, DeckTransitionPhase.ReturningToPage, DeckTransitionPhase.EnteringDeck), phases)
        assertTrue("only ${seen.size} states", seen.size >= 30)
    }

    @Test
    fun aTabThatOpensBeforeThePictureIsReadyIsNotPulled() {
        pull.begin()
        transition.placeOfPulledPage = { place.copy(tab = place.tab.copy(id = "t2")) }
        pictureIsReady()
        assertNull(transition.active)
        pull.by(300f)
        pull.end()
        assertEquals("the swipe still opens the tabs", 1, opened)
    }

    @Test
    fun aCaughtPageStaysWhereItIsUntilTheFingerMoves() {
        pull.begin()
        pictureIsReady()
        pull.by(400f)
        runBlocking {
            transition.syncTo(requireNotNull(transition.active))
            transition.progress.snapTo(0.5f)
        }
        pull.cancel()
        pull.begin()
        assertEquals("a finger that rests holds the page", 0.5f, transition.pullProgress, 0.001f)
        assertEquals(0.5f, transition.currentProgress(), 0.001f)
        pull.by(68f)
        assertEquals("up is towards the tabs", 0.6f, transition.pullProgress, 0.001f)
        pull.by(-136f)
        assertEquals(0.4f, transition.pullProgress, 0.001f)
        pull.by(68f)
        pull.end()
        assertEquals("only this swipe's own way counts", 0, opened)
        pull.begin()
        pull.by(80f)
        pull.end()
        assertEquals(1, opened)
        transition.cancel()
        pull.begin()
        pictureIsReady()
        assertEquals("a fresh swipe starts at the page", 0f, transition.pullProgress, 0f)
    }

    @Test
    fun aNewSwipeTakesThePageBackIntoTheHandWhileItReturns() {
        pull.begin()
        pictureIsReady()
        pull.by(300f)
        pull.cancel()
        pull.begin()
        assertEquals("no new picture is needed", 0, pictures.size)
        assertEquals(DeckTransitionPhase.PullingDeck, transition.active?.phase)
    }
}
