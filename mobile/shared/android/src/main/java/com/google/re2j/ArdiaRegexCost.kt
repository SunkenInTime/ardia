package com.google.re2j

internal class ArdiaRegexCost(val depth: Long, val expansion: Long)

internal object ArdiaRegexCosts {
    private const val CAP = Long.MAX_VALUE / 4

    fun parse(pattern: String): Regexp? =
        try {
            Parser.parse(pattern, RE2.PERL)
        } catch (error: PatternSyntaxException) {
            null
        }

    fun of(pattern: String): ArdiaRegexCost? = parse(pattern)?.let(::of)

    fun of(root: Regexp): ArdiaRegexCost {
        val depth = java.util.IdentityHashMap<Regexp, Long>()
        val expansion = java.util.IdentityHashMap<Regexp, Long>()
        val pending = ArrayDeque<Pair<Regexp, Boolean>>()
        pending.addLast(root to false)
        while (pending.isNotEmpty()) {
            val (node, visited) = pending.removeLast()
            if (node in depth) continue
            val subs = node.subs.orEmpty()
            if (!visited && subs.isNotEmpty()) {
                pending.addLast(node to true)
                for (sub in subs) if (sub !in depth) pending.addLast(sub to false)
                continue
            }
            val childDepth = subs.maxOfOrNull { depth.getValue(it) } ?: 0L
            val childSize = subs.fold(0L) { sum, sub -> add(sum, expansion.getValue(sub)) }
            val (nodeDepth, nodeSize) = when (node.op) {
                Regexp.Op.REPEAT -> repeat(node.min, node.max, childDepth, childSize)
                Regexp.Op.LITERAL, Regexp.Op.CHAR_CLASS -> 1L to maxOf(1L, (node.runes?.size ?: 0).toLong())
                else -> if (subs.isEmpty()) 1L to 1L else add(childDepth, 1L) to add(childSize, 1L)
            }
            depth[node] = nodeDepth
            expansion[node] = nodeSize
        }
        return ArdiaRegexCost(depth.getValue(root), expansion.getValue(root))
    }

    private fun repeat(min: Int, max: Int, sub: Long, size: Long): Pair<Long, Long> {
        if (min == 0 && max == 0) return 1L to 1L
        if (max == -1) {
            if (min <= 1) return add(sub, 1L) to add(size, 1L)
            return add(sub, 2L) to add(add(times(size, min.toLong()), 2L), 0L)
        }
        if (min == 1 && max == 1) return sub to size
        val optional = (max - min).toLong()
        val suffixDepth = if (optional > 0) add(sub, 2 * optional - 1) else 0L
        val nodeDepth = if (min > 0) add(maxOf(sub, suffixDepth), 1L) else suffixDepth
        val nodeSize = add(add(times(size, max.toLong()), times(optional, 2L)), 1L)
        return nodeDepth to nodeSize
    }

    private fun add(a: Long, b: Long): Long = if (a >= CAP - b) CAP else a + b

    private fun times(a: Long, b: Long): Long = if (a == 0L || b == 0L) 0L else if (a >= CAP / b) CAP else a * b
}
