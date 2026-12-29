package com.ardia.research

object SpokenAnswer {
    sealed interface Language {
        data object Undecided : Language
        data object English : Language
        data class Other(val tag: String) : Language
    }

    const val decidingLetters = 40

    fun text(answer: String): String = answer.split(newlines).mapNotNull(::block).map(::closed).joinToString("\n")

    fun blocks(answer: String): List<String> = text(answer).split('\n').filter { it.isNotEmpty() }

    fun isReadable(answer: String, dominantLanguage: (String) -> String?): Boolean {
        val spoken = text(answer)
        if (spoken.isEmpty()) return false
        return when (language(spoken, dominantLanguage)) {
            Language.English -> true
            is Language.Other -> false
            Language.Undecided -> spoken.codePoints().noneMatch(::isNonLatinLetter)
        }
    }

    fun language(text: String, dominantLanguage: (String) -> String?): Language {
        if (text.codePoints().filter(::isLetter).count() < decidingLetters) return Language.Undecided
        val dominant = dominantLanguage(text) ?: return Language.Undecided
        return if (isEnglish(dominant)) Language.English else Language.Other(dominant)
    }

    private fun isEnglish(tag: String): Boolean = tag.split('-', '_').first().equals("en", ignoreCase = true)

    internal fun isNonLatinLetter(scalar: Int): Boolean = Character.isLetter(scalar) && scalar > 0x24F && scalar !in 0x1E00..0x1EFF

    private fun isLetter(scalar: Int): Boolean = Character.isLetter(scalar) || Character.getType(scalar) in marks

    internal fun block(rawLine: String): String? {
        val line = trimmedSpaces(rawLine)
        if (line.isEmpty()) return null
        val parsed = ResearchAnswer.blocks(withoutListNumber(line)).firstOrNull() ?: return null
        return inline(parsed.text).ifEmpty { null }
    }

    internal fun withoutListNumber(line: String): String {
        val match = listNumberPattern.find(line) ?: return line
        return line.substring(match.range.last + 1)
    }

    internal fun inline(text: String): String {
        var cleaned = ResearchAnswer.withoutCitations(text)
        cleaned = linkPattern.replace(cleaned) { it.groupValues[1] }
        cleaned = cleaned.replace("*", "").replace("`", "").replace("__", "")
        cleaned = spacesPattern.replace(cleaned, " ")
        return trimmedSpaces(cleaned)
    }

    internal fun closed(text: String): String {
        val last = text.lastOrNull() ?: return text
        return if (last in ".!?:;…" || last in closers) text else "$text."
    }

    private fun trimmedSpaces(text: String): String = text.trim { it == '\t' || Character.getType(it) == Character.SPACE_SEPARATOR.toInt() }

    private val marks = setOf(Character.NON_SPACING_MARK.toInt(), Character.ENCLOSING_MARK.toInt(), Character.COMBINING_SPACING_MARK.toInt())
    private val closers = setOf('"', '\'', '”', '’', ')', ']')
    private val newlines = Regex("[\\n\\u000B\\u000C\\r\\u0085\\u2028\\u2029]")
    private val listNumberPattern = Regex("^\\p{Nd}{1,3}[.)][\\s\\p{Z}]+")
    private val linkPattern = Regex("\\[([^\\]\\[]+)\\]\\([^)\\s]*\\)")
    private val spacesPattern = Regex("[ \\t]{2,}")
}
