package com.ardia.android.ui

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class FieldLabelGuardTest {
    private fun callsOf(source: String): List<String> = Regex("""\b\w*TextField\(""").findAll(source).map { call ->
        var open = 0
        source.substring(call.range.last).takeWhile { letter ->
            if (letter == '(') open++
            if (letter == ')') open--
            open > 0
        }
    }.toList()

    @Test
    fun noTextFieldCarriesItsOwnContentDescription() {
        val root = File("src/main/kotlin/com/ardia/android")
        val calls = root.walkTopDown().filter { it.extension == "kt" }.flatMap { file ->
            callsOf(file.readText()).map { file.relativeTo(root).invariantSeparatorsPath to it }
        }.toList()
        assertTrue("found ${calls.size} text fields", calls.size > 10)
        assertEquals(
            "Compose reads a field's contentDescription letter by letter instead of its text. Use decorationBox = fieldLabel(...).",
            emptyList<String>(),
            calls.filter { "contentDescription" in it.second }.map { it.first },
        )
    }
}
