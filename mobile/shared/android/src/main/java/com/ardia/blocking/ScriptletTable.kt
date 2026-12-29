package com.ardia.blocking

class ScriptletTable {
    internal val bodies = ArrayList<List<String>>()
    internal val hosts = LinkedHashMap<String, MutableList<Int>>()
    internal val exceptions = LinkedHashMap<String, MutableList<Int>>()
    private val positions = HashMap<List<String>, Int>()

    internal sealed class Filter {
        class Run(val hosts: List<String>, val excluded: List<String>, val body: List<String>) : Filter()

        class Exception(val hosts: List<String>, val body: List<String>) : Filter()

        data object Skip : Filter()
    }

    val isEmpty: Boolean get() = hosts.isEmpty()

    internal val hasRules: Boolean get() = hosts.isNotEmpty() || exceptions.isNotEmpty()

    private fun index(body: List<String>): Int = positions.getOrPut(body) {
        bodies += body
        bodies.size - 1
    }

    internal class Cost(var units: Int = 0, var chars: Int = 0)

    internal fun add(body: List<String>, on: List<String>): Cost = put(hosts, body, on)

    internal fun except(body: List<String>, on: List<String>): Cost = put(exceptions, body, on)

    private fun put(map: MutableMap<String, MutableList<Int>>, body: List<String>, on: List<String>): Cost {
        val cost = Cost()
        val known = bodies.size
        val at = index(body)
        if (at == known) {
            cost.units++
            cost.chars += body.sumOf { it.length }
        }
        for (host in on) {
            val list = map[host] ?: ArrayList<Int>(1).also {
                map[host] = it
                cost.chars += host.length
            }
            if (at !in list) {
                list += at
                cost.units++
            }
        }
        return cost
    }

    internal fun merge(other: ScriptletTable) {
        for (host in other.hosts.keys.sorted()) for (at in other.hosts.getValue(host)) add(other.bodies[at], listOf(host))
        for (host in other.exceptions.keys.sorted()) for (at in other.exceptions.getValue(host)) except(other.bodies[at], listOf(host))
    }

    fun bodies(host: String?): List<List<String>> {
        val lower = host?.lowercase()
        if (lower.isNullOrEmpty()) return emptyList()
        val suffixes = suffixes(lower)
        val excepted = suffixes.flatMap { exceptions[it].orEmpty() }.map { bodies[it] }
        if (emptyList<String>() in excepted) return emptyList()
        val result = ArrayList<List<String>>()
        for (body in suffixes.flatMap { hosts[it].orEmpty() }.map { bodies[it] }) if (body !in excepted && body !in result) result += body
        return result
    }

    internal val isWellFormed: Boolean
        get() = (hosts.values + exceptions.values).all { list -> list.all { it in bodies.indices } }

    fun script(source: String?): String? {
        if (isEmpty || source.isNullOrEmpty()) return null
        return "$source(${json()});"
    }

    internal fun json(): String {
        val out = StringBuilder("{\"bodies\":[")
        bodies.forEachIndexed { at, body ->
            if (at > 0) out.append(',')
            out.append('[')
            body.forEachIndexed { position, text ->
                if (position > 0) out.append(',')
                out.append(BlockingScripts.jsString(text))
            }
            out.append(']')
        }
        out.append("],\"exceptions\":")
        indexMap(out, exceptions)
        out.append(",\"hosts\":")
        indexMap(out, hosts)
        return out.append('}').toString()
    }

    private fun indexMap(out: StringBuilder, map: Map<String, List<Int>>) {
        out.append('{')
        map.keys.sorted().forEachIndexed { at, host ->
            if (at > 0) out.append(',')
            out.append(BlockingScripts.jsString(host)).append(":[").append(map.getValue(host).joinToString(",")).append(']')
        }
        out.append('}')
    }

    override fun equals(other: Any?): Boolean =
        other is ScriptletTable && bodies == other.bodies && hosts == other.hosts && exceptions == other.exceptions

    override fun hashCode(): Int = bodies.hashCode() * 31 + hosts.hashCode()

    companion object {
        internal val supported = mapOf(
            "trusted-replace-argument" to "trusted-replace-argument",
            "trusted-ra" to "trusted-replace-argument",
        )
        private val wholeNumber = Regex("-?[0-9]+")
        private const val EXCEPTION_MARKER = "#@#+js("
        private const val RUN_MARKER = "##+js("

        val source: String? by lazy {
            ScriptletTable::class.java.getResourceAsStream("/ardia-scriptlets.js")
                ?.bufferedReader(Charsets.UTF_8)?.use { it.readText() }?.removeSuffix("\n")
        }

        internal fun restore(bodies: List<List<String>>, hosts: Map<String, List<Int>>, exceptions: Map<String, List<Int>>): ScriptletTable? {
            val table = ScriptletTable()
            for (body in bodies) {
                if (table.positions.put(body, table.bodies.size) != null) return null
                table.bodies += body
            }
            hosts.forEach { (host, indices) -> table.hosts[host] = indices.toMutableList() }
            exceptions.forEach { (host, indices) -> table.exceptions[host] = indices.toMutableList() }
            if (!table.isWellFormed) return null
            if (table.hosts.values.any { indices -> indices.any { !runs(table.bodies[it]) } }) return null
            if (table.exceptions.values.any { indices -> indices.any { at -> table.bodies[at].firstOrNull().let { it != null && it !in supported.values } } }) return null
            return table
        }

        fun trusts(listId: String): Boolean = listId.startsWith("ublock-")

        internal fun suffixes(host: String): List<String> {
            val result = arrayListOf(host)
            var rest = host
            while (true) {
                val dot = rest.indexOf('.')
                if (dot < 0) break
                rest = rest.substring(dot + 1)
                if (rest.contains('.')) result += rest
            }
            return result
        }

        internal fun parse(line: String, trusted: Boolean): Filter? {
            val exceptionAt = line.indexOf(EXCEPTION_MARKER)
            val runAt = if (exceptionAt >= 0) -1 else line.indexOf(RUN_MARKER)
            if (exceptionAt < 0 && runAt < 0) return null
            val isException = exceptionAt >= 0
            val markerStart = if (isException) exceptionAt else runAt
            val markerEnd = markerStart + if (isException) EXCEPTION_MARKER.length else RUN_MARKER.length
            if (!line.endsWith(")")) return Filter.Skip
            val hosts = ArrayList<String>()
            val excluded = ArrayList<String>()
            for (part in line.substring(0, markerStart).split(',')) {
                val entry = trimSpaces(part)
                if (entry.isEmpty()) continue
                val negative = entry.startsWith("~")
                val domain = FilterParser.normalizeDomain(if (negative) entry.substring(1) else entry)
                if (domain == null) {
                    if (negative) return Filter.Skip
                    continue
                }
                if (negative) excluded += domain else hosts += domain
            }
            if (hosts.isEmpty() || (isException && excluded.isNotEmpty())) return Filter.Skip
            val args = arguments(line.substring(markerEnd, line.length - 1)) ?: return Filter.Skip
            val first = args.firstOrNull() ?: return if (isException) Filter.Exception(hosts, emptyList()) else Filter.Skip
            val requested = first.removeSuffix(".js")
            val name = supported[requested] ?: return Filter.Skip
            if (!trusted && !isException && name.startsWith("trusted-")) return Filter.Skip
            val body = listOf(name) + args.drop(1)
            if (isException) return Filter.Exception(hosts, body)
            if (!runs(body)) return Filter.Skip
            return Filter.Run(hosts, excluded, body)
        }

        internal fun runs(body: List<String>): Boolean {
            if (body.firstOrNull() != "trusted-replace-argument") return false
            if (body.size < 3 || body[1].isEmpty() || !wholeNumber.matches(body[2])) return false
            val value = body.getOrElse(3) { "" }
            val extra = body.drop(4)
            if (extra.size % 2 != 0 || extra.indices.step(2).any { extra[it] != "condition" }) return false
            if (listOf("repl:", "add:", "json:").any { value.startsWith(it) }) return false
            return !(value.startsWith("{") && value.endsWith("}"))
        }

        private fun isSpace(char: Char): Boolean = char == '\t' || Character.getType(char) == Character.SPACE_SEPARATOR.toInt()

        private fun trimSpaces(text: String): String = text.trim(::isSpace)

        private val quotes = setOf('\'', '"', '`')

        internal fun arguments(text: String): List<String>? {
            val args = ArrayList<String>()
            var index = 0
            fun skipSpaces() {
                while (index < text.length && (text[index] == ' ' || text[index] == '\t')) index++
            }
            skipSpaces()
            if (index == text.length) return args
            while (true) {
                skipSpaces()
                val value = StringBuilder()
                if (index < text.length && text[index] in quotes) {
                    val quote = text[index]
                    index++
                    var closed = false
                    while (index < text.length) {
                        val char = text[index]
                        if (char == '\\' && index + 1 < text.length && text[index + 1] == quote) {
                            value.append(quote)
                            index += 2
                            continue
                        }
                        index++
                        if (char == quote) {
                            closed = true
                            break
                        }
                        value.append(char)
                    }
                    if (!closed) return null
                    skipSpaces()
                    if (index != text.length && text[index] != ',') return null
                    args += value.toString()
                } else {
                    while (index < text.length && text[index] != ',') {
                        if (text[index] == '\\' && index + 1 < text.length && text[index + 1] == ',') {
                            value.append(',')
                            index += 2
                            continue
                        }
                        value.append(text[index])
                        index++
                    }
                    args += trimSpaces(value.toString())
                }
                if (index >= text.length) return args
                index++
            }
        }
    }
}
