package com.ardia.blocking

internal object Preparser {
    private val tokens = setOf("ext_ublock", "env_chromium", "env_mobile", "cap_user_stylesheet")
    private const val LONGEST_EXPRESSION = 256
    private const val DEEPEST_NESTING = 16
    const val DEEPEST_BLOCKS = 64

    fun listFixes(id: String, rules: Set<String>): List<String> {
        if (id != "easyprivacy") return emptyList()
        return buildList {
            for (url in listOf("||x.com/i/api/1.1/graphql/app_context.json", "||x.com/1.1/graphql/app_context.json")) {
                if (url !in rules) continue
                add("@@$url|\$xhr,1p,domain=x.com")
                add("@@$url?\$xhr,1p,domain=x.com")
            }
            if (rules.any { it.startsWith("||bifrost-api.hotstar.com") }) add("@@||bifrost-api.hotstar.com^\$1p,domain=hotstar.com")
        }
    }

    fun holds(expression: String): Boolean {
        if (expression.length > LONGEST_EXPRESSION) return false
        val reader = Reader(expression.filterNot { it.isWhitespace() })
        val value = reader.either() ?: return false
        return value && reader.index == reader.text.length
    }

    class Blocks {
        private val conditions = ArrayList<Pair<Boolean, Boolean>>()
        private var overflow = 0

        val applies: Boolean get() = overflow == 0 && (conditions.lastOrNull()?.let { it.first && it.second } ?: true)

        fun directive(line: String, isWhole: Boolean = true): Boolean {
            when {
                opensBlock(line) -> if (overflow > 0 || conditions.size >= DEEPEST_BLOCKS) overflow++ else conditions += applies to (applies && isWhole && holds(line.drop(5)))
                line.startsWith("!#else") -> if (overflow == 0) conditions.removeLastOrNull()?.let { conditions += it.first to !it.second }
                line.startsWith("!#endif") -> if (overflow > 0) overflow-- else conditions.removeLastOrNull()
                else -> return false
            }
            return true
        }

        private fun opensBlock(line: String): Boolean = line.startsWith("!#if") && (line.length == 4 || line[4].isWhitespace())
    }

    private class Reader(val text: String) {
        var index = 0
        private var depth = 0

        private fun take(symbol: String): Boolean {
            if (!text.startsWith(symbol, index)) return false
            index += symbol.length
            return true
        }

        fun either(): Boolean? {
            var value = both() ?: return null
            while (take("||")) value = (both() ?: return null) || value
            return value
        }

        private fun both(): Boolean? {
            var value = single() ?: return null
            while (take("&&")) value = (single() ?: return null) && value
            return value
        }

        private fun single(): Boolean? {
            depth++
            try {
                if (depth > DEEPEST_NESTING) return null
                if (take("!")) return single()?.not()
                if (take("(")) {
                    val value = either() ?: return null
                    return if (take(")")) value else null
                }
                val start = index
                while (index < text.length && (text[index].isLetterOrDigit() || text[index] == '_')) index++
                if (index == start) return null
                return text.substring(start, index) in tokens
            } finally {
                depth--
            }
        }
    }
}
