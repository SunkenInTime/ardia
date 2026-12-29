package com.ardia.android.ui

import androidx.compose.animation.core.TargetBasedAnimation
import androidx.compose.animation.core.VectorConverter
import androidx.compose.ui.geometry.Rect
import com.ardia.android.browse.SearchOrigin
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SearchMorphTest {
    private val field = Rect(48f, 1400f, 1032f, 1520f)
    private val pill = Rect(200f, 2200f, 880f, 2296f)

    @Test
    fun switchingToIncognitoKeepsOnlyLocalRowsForTheCurrentQuery() {
        val results = SearchRows("exam", listOf("local"), listOf("local", "remote"))
        assertEquals(listOf("local", "remote"), results.shown("exam", incognito = false))
        assertEquals(listOf("local"), results.shown("exam", incognito = true))
        assertEquals(emptyList<String>(), results.shown("", incognito = false))
    }

    @Test
    fun rowsStayWhileTheNextLettersRowsAreOnTheirWay() {
        val hel = SearchRows("hel", listOf("hel"), listOf("hel", "hello", "help", "helm"))
        assertEquals(listOf("hel", "hello", "help", "helm"), hel.shown("hell", incognito = false))
        assertEquals(listOf("hel"), hel.shown("hell", incognito = true))

        val hell = hel.followedBy("hell", listOf("hell")) { it }
        assertEquals(listOf("hell", "hello", "help", "helm"), hell.shown("hell", incognito = false))
        assertEquals(listOf("hell"), hell.shown("hell", incognito = true))

        val hello = hell.followedBy("hello", listOf("hello")) { it }
        assertEquals(listOf("hello", "help", "helm", "hell"), hello.shown("hello", incognito = false))
        assertEquals(listOf("hell"), SearchRows("hel", listOf("hel", "helm")).followedBy("hell", listOf("hell")) { it }.shown("hell", incognito = false))
        assertEquals(listOf("hello", "hello kitty"), hello.copy(merged = listOf("hello", "hello kitty")).shown("hello", incognito = false))
    }

    @Test
    fun anchoredSearchRevealsTheEditableFieldWhileTheSheetRises() {
        val opening = TargetBasedAnimation(SearchMorph.openSpec(reduceMotion = false), Float.VectorConverter, 0f, 1f)
        val opacity = (0..300).map { ms ->
            SearchMorph.fieldAlpha(anchored = true, progress = opening.getValueFromNanos(ms * 1_000_000L))
        }
        assertTrue(opacity.zipWithNext().all { (a, b) -> a <= b })
        assertTrue("Field at 100 ms: ${opacity[100]}", opacity[100] >= 0.35f)
        assertTrue("Field at 180 ms: ${opacity[180]}", opacity[180] >= 0.95f)
    }

    @Test
    fun morphStartsOnTheAnchorAndLandsOnTheField() {
        val lead = SearchMorph.leadFrame(pill, field)
        assertEquals(pill, lead)
        assertEquals(pill, SearchMorph.morphFrame(lead, field, 0f))
        assertEquals(field, SearchMorph.morphFrame(lead, field, 1f))
        val half = SearchMorph.morphFrame(lead, field, 0.5f)
        assertEquals((pill.left + field.left) / 2f, half.left, 0.01f)
        assertEquals((pill.top + field.top) / 2f, half.top, 0.01f)
        assertEquals((pill.width + field.width) / 2f, half.width, 0.01f)
        assertEquals((pill.height + field.height) / 2f, half.height, 0.01f)
    }

    @Test
    fun onlyOneSearchFieldIsSeenWhileTheKeyboardCarriesThePanelUp() {
        val opening = TargetBasedAnimation(SearchMorph.openSpec(reduceMotion = false), Float.VectorConverter, 0f, 1f)
        val atStart = Rect(48f, 2190f, 1032f, 2300f)
        for (keyboardMs in listOf(0, 150, 285, 600)) for (ms in 0..700) {
            val progress = opening.getValueFromNanos(ms * 1_000_000L)
            val raised = if (keyboardMs == 0) 0f else 900f * (ms.toFloat() / keyboardMs).coerceAtMost(1f)
            val field = atStart.translate(0f, -raised)
            val shape = SearchMorph.openingFrame(pill, atStart, field, progress)
            if (ms == 0) assertEquals(pill, shape)
            if (SearchMorph.fieldAlpha(anchored = true, progress) == 0f) continue
            val apart = kotlin.math.abs(shape.center.y - field.center.y)
            assertTrue("keyboard $keyboardMs ms, after $ms ms: $apart px apart", apart <= field.height * 0.05f)
        }
    }

    @Test
    fun thePageNeverShowsThroughThePanelOnceItsFieldIsSeen() {
        assertEquals(0f, SearchMorph.panelAlpha(0f), 0f)
        for (step in 0..100) {
            val progress = step / 100f
            if (SearchMorph.fieldAlpha(anchored = true, progress) > 0f) assertEquals(1f, SearchMorph.panelAlpha(progress), 0f)
        }
        val opening = TargetBasedAnimation(SearchMorph.openSpec(reduceMotion = false), Float.VectorConverter, 0f, 1f)
        assertEquals("the panel is solid after 60 ms", 1f, SearchMorph.panelAlpha(opening.getValueFromNanos(60_000_000L)), 0f)
    }

    @Test
    fun withoutAnAnchorTheFieldRisesFromATuckedNarrowFrame() {
        val lead = SearchMorph.leadFrame(null, field)
        assertEquals(field.width * 0.6f, lead.width, 0.01f)
        assertEquals(field.center.x, lead.center.x, 0.01f)
        assertEquals(field.top + 36f, lead.top, 0.01f)
        assertEquals(lead, SearchMorph.leadFrame(Rect(10f, 10f, 10f, 40f), field))
    }

    @Test
    fun morphNeverProducesNegativeSizes() {
        val frame = SearchMorph.morphFrame(Rect(0f, 0f, 10f, 10f), Rect(0f, 0f, 0f, 0f), 1.5f)
        assertEquals(0f, frame.width, 0f)
        assertEquals(0f, frame.height, 0f)
    }

    @Test
    fun scrimTracksTheSheetUpToThirtyTwoPercent() {
        assertEquals(0f, SearchMorph.scrimAlpha(0f), 0f)
        assertEquals(0.16f, SearchMorph.scrimAlpha(0.5f), 0.0001f)
        assertEquals(0.32f, SearchMorph.scrimAlpha(1f), 0.0001f)
        assertEquals(0.32f, SearchMorph.scrimAlpha(1.2f), 0.0001f)
    }

    @Test
    fun theRealFieldTakesOverAtTheEndOfTheMorph() {
        assertEquals(1f, SearchMorph.fieldAlpha(anchored = false, progress = 0f), 0f)
        assertEquals(0f, SearchMorph.fieldAlpha(anchored = true, progress = 0.5f), 0f)
        assertEquals(1f, SearchMorph.fieldAlpha(anchored = true, progress = 1f), 0.0001f)
        assertEquals(0.5f, SearchMorph.fieldAlpha(anchored = true, progress = 0.8f), 0.001f)
        assertEquals(0f, SearchMorph.capsuleAlpha(0f), 0f)
        assertEquals(1f, SearchMorph.capsuleAlpha(0.6f), 0f)
        assertEquals(0.5f, SearchMorph.capsuleAlpha(0.8f), 0.001f)
        assertEquals(0f, SearchMorph.capsuleAlpha(1f), 0f)
    }

    @Test
    fun unanchoredSheetRisesAThirdOfItsHeight() {
        assertEquals(300f, SearchMorph.riseOffset(0f, 900f), 0.01f)
        assertEquals(0f, SearchMorph.riseOffset(1f, 900f), 0.01f)
    }

    @Test
    fun anchorsKeepTheLatestPositiveRectPerOrigin() {
        val anchors = SearchAnchors()
        assertNull(anchors.rect(SearchOrigin.Page))
        anchors.note(SearchOrigin.Page, pill)
        anchors.note(SearchOrigin.Page, Rect(0f, 0f, 0f, 10f))
        assertEquals(pill, anchors.rect(SearchOrigin.Page))
        assertNull(anchors.rect(SearchOrigin.Deck))
        anchors.forget(SearchOrigin.Page)
        assertNull(anchors.rect(SearchOrigin.Page))
    }

    @Test
    fun keywordAndSpaceEntersAScopeOnlyForASingleWord() {
        assertEquals("yt", SearchScopeRules.keywordBeforeSpace("yt", "yt "))
        assertNull(SearchScopeRules.keywordBeforeSpace("", " "))
        assertNull(SearchScopeRules.keywordBeforeSpace("yt foo", "yt foo "))
        assertNull(SearchScopeRules.keywordBeforeSpace("yt", "ytx"))
        assertNull(SearchScopeRules.keywordBeforeSpace("yt", "yt  "))
    }
}
