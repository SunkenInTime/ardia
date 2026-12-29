package com.google.re2j

internal object RegexCostOracle {
    fun simplifiedDepth(pattern: String): Long? {
        val simplified = Simplify.simplify(ArdiaRegexCosts.parse(pattern) ?: return null)
        var deepest = 0L
        val pending = ArrayDeque<Pair<Regexp, Long>>()
        pending.addLast(simplified to 1L)
        while (pending.isNotEmpty()) {
            val (node, level) = pending.removeLast()
            deepest = maxOf(deepest, level)
            for (sub in node.subs.orEmpty()) pending.addLast(sub to level + 1)
        }
        return deepest
    }

    fun simplifiedVisits(pattern: String): Long? {
        val simplified = Simplify.simplify(ArdiaRegexCosts.parse(pattern) ?: return null)
        var visits = 0L
        val pending = ArrayDeque<Regexp>()
        pending.addLast(simplified)
        while (pending.isNotEmpty()) {
            val node = pending.removeLast()
            visits += maxOf(1, if (node.op == Regexp.Op.LITERAL || node.op == Regexp.Op.CHAR_CLASS) node.runes?.size ?: 0 else 1)
            for (sub in node.subs.orEmpty()) pending.addLast(sub)
        }
        return visits
    }
}
