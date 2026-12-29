package com.ardia.research

import com.ardia.research.SpokenAnswer.Language
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SpokenAnswerTest {
    private val iPhoneRecognized = mapOf(
        "The Golden Gate Bridge opened in 1937 and is painted orange." to "en",
        "Le pont du Golden Gate a été inauguré en 1937 et il est peint en orange." to "fr",
        "Der Eiffelturm wurde 1889 für die Weltausstellung in Paris gebaut. Er ist hoch." to "de",
        "The Golden Gate Bridge opened in 1937. It is painted orange." to "en",
    )
    private val recognized: (String) -> String? = { iPhoneRecognized.getValue(it) }

    @Test
    fun cleaningDropsCitationsLinksAndMarkdown() {
        val answer = listOf(
            "## The **Golden Gate** Bridge",
            "It opened in 1937 [1][2] and spans 1,280 m [3, 4].",
            "- Designed by *Joseph Strauss* [2]",
            "1. Painted `International Orange` [5]",
            "See [the history](https://example.com/history) for more.",
            "Key facts:",
        ).joinToString("\n")
        val spoken = listOf(
            "The Golden Gate Bridge.",
            "It opened in 1937 and spans 1,280 m.",
            "Designed by Joseph Strauss.",
            "Painted International Orange.",
            "See the history for more.",
            "Key facts.",
        ).joinToString("\n")
        assertEquals(spoken, SpokenAnswer.text(answer))
    }

    @Test
    fun aLineWithNoEndGetsAFullStop() {
        assertEquals("Everest is tall. It was first climbed in 1953.", SpokenAnswer.text("Everest is tall [1]. It was first climbed in 1953."))
        assertEquals("A partial line with no end.", SpokenAnswer.text("A partial line with no end"))
        assertEquals("Dr. Smith paid 3.5 million vs. the plan.", SpokenAnswer.text("Dr. Smith paid 3.5 million vs. the plan"))
    }

    @Test
    fun blocksAreTheCleanedLinesInOrder() {
        assertEquals(listOf("History.", "The bridge opened in 1937.", "Orange."), SpokenAnswer.blocks("## History\nThe bridge opened in 1937 [1].\n\n- Orange [2]"))
        assertEquals(emptyList<String>(), SpokenAnswer.blocks("  \n"))
    }

    @Test
    fun languageGateWaitsForEnoughTextThenDecides() {
        assertEquals(Language.Undecided, SpokenAnswer.language("Short.", recognized))
        assertEquals(Language.English, SpokenAnswer.language("The Golden Gate Bridge opened in 1937 and is painted orange.", recognized))
        assertEquals(Language.Other("fr"), SpokenAnswer.language("Le pont du Golden Gate a été inauguré en 1937 et il est peint en orange.", recognized))
        assertFalse(SpokenAnswer.isReadable("Der Eiffelturm wurde 1889 für die Weltausstellung in Paris gebaut. Er ist hoch.", recognized))
        assertTrue(SpokenAnswer.isReadable("The Golden Gate Bridge opened in 1937 [1]. It is painted orange.", recognized))
        assertTrue(SpokenAnswer.isReadable("Yes [1].", recognized))
        assertTrue(SpokenAnswer.isReadable("Café au lait, naïve résumé.", recognized))
        assertTrue(SpokenAnswer.isReadable("Cafe\u0301 au lait, nai\u0308ve re\u0301sume\u0301.", recognized))
        val english = "The Golden Gate Bridge opened in 1937 and is painted orange."
        assertEquals(Language.English, SpokenAnswer.language(english) { "en-US" })
        assertEquals(Language.English, SpokenAnswer.language(english) { "en_GB" })
        assertEquals(Language.Other("eng"), SpokenAnswer.language(english) { "eng" })
        assertEquals(Language.Other("fr-CA"), SpokenAnswer.language(english) { "fr-CA" })
        assertFalse(SpokenAnswer.isReadable("東京は日本の首都です。", recognized))
        assertFalse(SpokenAnswer.isReadable("Москва — столица.", recognized))
        assertFalse(SpokenAnswer.isReadable("[1]", recognized))
    }
}
