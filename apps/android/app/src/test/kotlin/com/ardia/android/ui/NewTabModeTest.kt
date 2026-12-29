package com.ardia.android.ui

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class NewTabModeTest {
    @Test
    fun onlyScreensNamedByTheModeOpenANewTabInTheCurrentMode() {
        val ui = File("src/main/kotlin/com/ardia/android/ui")
        val current = Regex("""browser(::newTab\b|\.newTab\(\))""")
        val users = ui.walkTopDown().filter { it.extension == "kt" && current.containsMatchIn(it.readText()) }.map { it.name }.toSortedSet()
        assertEquals(sortedSetOf("StartCustomization.kt", "StartScreen.kt", "TabDeck.kt"), users)
    }

    @Test
    fun menuItemsNamedNewTabOpenARegularTab() {
        val ui = File("src/main/kotlin/com/ardia/android/ui")
        val regular = Regex("""\b(browser\.newRegularTab|onNewRegularTab)\(\)""")
        val items = ui.walkTopDown().filter { it.extension == "kt" }.flatMap { file ->
            calls(file.readText(), "menuItem").filter { """Text("New Tab")""" in it }.map { file.name to it }
        }.toList()
        assertTrue(items.map { it.first }.containsAll(listOf("BottomBar.kt", "StartScreen.kt")))
        assertEquals(emptyList<Pair<String, String>>(), items.filterNot { regular.containsMatchIn(it.second) })
        val deckBar = calls(File(ui, "TabDeck.kt").readText(), "DeckBar").single()
        assertTrue(Regex("""\bonNewRegularTab = browser::newRegularTab\b""").containsMatchIn(deckBar))
    }

    private fun calls(source: String, name: String): List<String> =
        Regex("""\b$name\(""").findAll(source).map { match ->
            var depth = 0
            source.substring(match.range.last).takeWhile {
                if (it == '(') depth++
                if (it == ')') depth--
                depth > 0
            }
        }.toList()
}
