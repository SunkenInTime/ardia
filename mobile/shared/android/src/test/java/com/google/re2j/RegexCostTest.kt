package com.google.re2j

import com.ardia.blocking.ListRegex
import java.util.Random
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class RegexCostTest {
    private fun cost(pattern: String) = ArdiaRegexCosts.of(pattern)!!

    @Test
    fun repeatsAfterBracedEscapesAndAlternationsAreMeasuredAsRe2jBuildsThem() {
        val alternations = "a(?:b|".repeat(900) + "z" + ")".repeat(900)
        for (pattern in listOf("\\p{L}{0,1000}", "\\x{61}{0,1000}", alternations)) {
            val real = RegexCostOracle.simplifiedDepth(pattern)!!
            assertTrue("$pattern is $real deep in RE2J", real > ListRegex.MAX_TREE_DEPTH)
            assertTrue("$pattern measured ${cost(pattern).depth}, RE2J builds $real", cost(pattern).depth >= real)
        }
        val literalBrace = "a{ 0,1000}"
        assertEquals(RegexCostOracle.simplifiedDepth(literalBrace), cost(literalBrace).depth)
        assertTrue(cost(literalBrace).depth < 10)
    }

    @Test
    fun aNestedRepeatWorthBillionsOfVisitsIsMeasuredWithoutExpandingIt() {
        val pattern = "x{(?:(?:a{1000}){1000}){1000}}"
        val started = System.nanoTime()
        val measured = cost(pattern)
        val millis = (System.nanoTime() - started) / 1_000_000
        assertTrue("expansion ${measured.expansion}", measured.expansion > 1_000_000_000L)
        assertTrue("measuring took $millis ms", millis < 200)
    }

    @Test
    fun ourNumbersAreNeverBelowRe2jsOwnTree() {
        val random = Random(6236)
        val atoms = listOf("a", "[a-z]", "\\d", "\\p{L}", "\\x{61}", ".", "ab")
        fun quantifier(): String = when (random.nextInt(9)) {
            0 -> "*"
            1 -> "+"
            2 -> "?"
            3 -> "{${random.nextInt(4)}}"
            4 -> "{${random.nextInt(4)},}"
            5 -> random.nextInt(4).let { low -> "{$low,${low + random.nextInt(5)}}" }
            else -> ""
        }
        fun expression(depth: Int): String {
            val parts = (1..1 + random.nextInt(3)).map {
                val atom = if (depth > 0 && random.nextInt(3) == 0) {
                    val inner = (1..1 + random.nextInt(3)).joinToString("|") { expression(depth - 1) }
                    "(?:$inner)"
                } else {
                    atoms[random.nextInt(atoms.size)]
                }
                atom + quantifier()
            }
            return parts.joinToString("")
        }
        var checked = 0
        repeat(2_000) {
            val pattern = expression(4)
            val realDepth = RegexCostOracle.simplifiedDepth(pattern) ?: return@repeat
            val realVisits = RegexCostOracle.simplifiedVisits(pattern) ?: return@repeat
            val measured = cost(pattern)
            assertTrue("$pattern depth ${measured.depth} < $realDepth", measured.depth >= realDepth)
            assertTrue("$pattern expansion ${measured.expansion} < $realVisits", measured.expansion >= realVisits)
            checked++
        }
        assertTrue(checked > 1_500)
    }
}
