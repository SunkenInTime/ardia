package com.ardia.blocking

import java.io.File
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.runBlocking
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ScriptletReviewTest {
    private val rule = "example.com##+js(trusted-ra, Element.prototype.setAttribute, 1, x)"

    @Test
    fun aDocumentExceptionInsideABlockThatDoesNotHoldLeavesTheScriptletOn() {
        val list = FilterParser.parse("!#if env_firefox\n@@||example.com^\$document\n!#endif\n$rule", "ublock-filters")
        assertEquals(1, list.scriptlets.bodies("example.com").size)
        assertEquals(listOf("example.com"), list.documentAllows)
    }

    @Test
    fun anIndentedDirectiveLongerThanTheLineCapStillOpensItsBlock() {
        for (indent in listOf(" ", " ".repeat(257))) {
            val list = FilterParser.parse("$indent!#if env_firefox" + " ".repeat(16_384) + "\n$rule\n!#endif\nafter.example##+js(trusted-ra, a.b, 0, x)", "ublock-filters")
            assertTrue(list.scriptlets.bodies("example.com").isEmpty())
            assertEquals(1, list.scriptlets.bodies("after.example").size)
        }
        val indentedPastTheCap = FilterParser.parse(" ".repeat(16_384) + "!#if env_chromium\n$rule\n!#endif", "ublock-filters")
        assertTrue(indentedPastTheCap.scriptlets.bodies("example.com").isEmpty())
        val atTheCap = " !#if env_chromium".padEnd(16_384) + "\r\n!#else\r\n$rule\r\n!#endif"
        assertTrue(FilterParser.parse(atTheCap, "ublock-filters").scriptlets.bodies("example.com").isEmpty())
        assertTrue(FilterParser.parse(atTheCap.reader().buffered(), "ublock-filters").scriptlets.bodies("example.com").isEmpty())
    }

    @Test
    fun aConditionCutOffAtTheLineCapDoesNotHoldOnWhatIsLeftOfIt() {
        val list = FilterParser.parse("!#if env_chromium" + " ".repeat(16_384) + "&& env_firefox\n$rule\n!#endif\nafter.example##+js(trusted-ra, a.b, 0, x)", "ublock-filters")
        assertTrue(list.scriptlets.bodies("example.com").isEmpty())
        assertEquals(1, list.scriptlets.bodies("after.example").size)
    }

    @Test
    fun anIfWhoseWholeConditionSitsPastTheLineCapStillOpensABlockThatDoesNotHold() {
        val cutOff = "!#if" + " ".repeat(16_384) + "env_chromium"
        val alone = FilterParser.parse("$cutOff\n$rule\n!#endif\nafter.example##+js(trusted-ra, a.b, 0, x)", "ublock-filters")
        assertTrue(alone.scriptlets.bodies("example.com").isEmpty())
        assertEquals(1, alone.scriptlets.bodies("after.example").size)
        val nested = FilterParser.parse("!#if env_firefox\n$cutOff\n!#endif\n$rule\n!#endif\nafter.example##+js(trusted-ra, a.b, 0, x)", "ublock-filters")
        assertTrue(nested.scriptlets.bodies("example.com").isEmpty())
        assertEquals(1, nested.scriptlets.bodies("after.example").size)
        assertTrue(FilterParser.parse("!#if\tenv_firefox\n$rule\n!#endif", "ublock-filters").scriptlets.bodies("example.com").isEmpty())
    }

    @Test
    fun aConditionAsLongAsTheLongestAllowedStillHoldsSoItsElseStaysOff() {
        val list = FilterParser.parse("!#if " + " ".repeat(244) + "env_chromium\n!#else\n$rule\n!#endif\nafter.example##+js(trusted-ra, a.b, 0, x)", "ublock-filters")
        assertTrue(list.scriptlets.bodies("example.com").isEmpty())
        assertEquals(1, list.scriptlets.bodies("after.example").size)
    }

    @Test
    fun blocksNestedPastTheCapStayOffAndTheirEndsStillMatch() {
        val depth = 200
        val text = "!#if ext_ublock\n".repeat(depth) + "inside.example##+js(trusted-ra, a.b, 0, x)\n" + "!#endif\n".repeat(depth) + "after.example##+js(trusted-ra, a.b, 0, x)"
        val list = FilterParser.parse(text, "ublock-filters")
        assertTrue(list.scriptlets.bodies("inside.example").isEmpty())
        assertEquals(1, list.scriptlets.bodies("after.example").size)
        assertEquals(1, FilterParser.parse("!#if ext_ublock\n".repeat(8) + "shallow.example##+js(trusted-ra, a.b, 0, x)", "ublock-filters").scriptlets.bodies("shallow.example").size)
    }

    @Test
    fun aCacheFromAnotherListIsNotTakenForThisOne() = runBlocking {
        val catalog = FilterListCatalog("test", listOf(Fixture.entry("ublock-filters"), Fixture.entry("easylist")))
        Fixture(catalog).use { fixture ->
            fixture.downloader.serve("https://lists.test/ublock-filters.txt", "! uBO\nplanted.example##+js(trusted-ra, Element.prototype.setAttribute, 1, x)")
            fixture.downloader.serve("https://lists.test/easylist.txt", "! EL1\nplanted.example##+js(trusted-ra, Element.prototype.setAttribute, 1, y)")
            val settings = BlockingSettings(fixture.store)
            ContentBlocker(settings, fixture.lists(), fixture.scope).refreshIfDue(fixture.clock.now)
            val sources = File(fixture.directory.file, "Lists")
            val compiled = File(fixture.directory.file, "Compiled")
            val trusted = File(sources, "ublock-filters.txt")
            val other = File(sources, "easylist.txt")
            assertEquals(trusted.length(), other.length())
            assertTrue(other.setLastModified(trusted.lastModified()))
            File(compiled, "ublock-filters.bin").copyTo(File(compiled, "easylist.bin"), overwrite = true)
            fixture.lists().setEnabled("ublock-filters", false).join()

            val relaunched = ContentBlocker(settings, fixture.lists(), fixture.scope)
            relaunched.prepare()
            assertFalse(relaunched.hasScriptlets("https://planted.example/", isPrivate = false))
        }
    }

    @Test
    fun aListRightAtItsBudgetIsServedFromItsCacheOnTheNextLaunch() = runBlocking {
        val text = listOf(
            "! budget",
            "0.0.0.0 tracker.example",
            "||ads.example^\$script",
            "news.example##.b\u00E4nner",
            "@@||quiet.example^\$document",
            "shop.example,people.example##+js(trusted-ra, Element.prototype.setAttribute, 1, \u00E9)",
            "people.example#@#+js()",
        ).joinToString("\n")
        val parsed = FilterParser.parse(text, "ublock-filters")
        val catalog = FilterListCatalog("test", listOf(Fixture.entry("ublock-filters")))
        Fixture(catalog).use { fixture ->
            fixture.downloader.serve("https://lists.test/ublock-filters.txt", text)
            val budget = ListBudget(maxRulesPerList = parsed.ruleUnits, maxCharsPerList = parsed.textChars)
            fun lists() = FilterLists(fixture.directory.file, fixture.store, fixture.downloader, listOf("en-US"), isMobile = true, catalog = catalog, clock = { fixture.clock.now }, scope = fixture.scope, budget = budget)
            val first = lists()
            first.updateNow()
            assertEquals(1, first.lastBuildStats.parsed)
            val again = lists()
            again.loadCompiled()
            assertEquals("a list at its budget must come back from its cache, not be parsed on every launch", 1, again.lastBuildStats.reused)
            assertEquals(0, again.lastBuildStats.parsed)
        }
    }

    @Test
    fun aCacheWrittenInTheEarlierFormatIsParsedAgain() {
        TempDirectory().use { directory ->
            val file = File(directory.file, "ublock-filters.bin")
            CompiledListFile.write(file, FilterParser.parse(rule, "ublock-filters"), 1, 2)
            val bytes = file.readBytes()
            for (earlier in listOf(5, 6, 7, 8, 9, 10, 11)) {
                val payload = bytes.copyOf(bytes.size - 8)
                java.nio.ByteBuffer.wrap(payload).putInt(4, earlier)
                val crc = java.util.zip.CRC32().apply { update(payload) }.value
                file.writeBytes(payload + java.nio.ByteBuffer.allocate(8).putLong(crc).array())
                assertNull("a format-$earlier cache from before a parser fix must be parsed again", CompiledListFile.read(file, "ublock-filters", 1, 2))
            }
        }
    }

    @Test
    fun aScriptletWithMoreArgumentsThanTheRuleBudgetIsStillServedFromItsCache() = runBlocking {
        val text = "example.com##+js(trusted-ra, a.b, 0, x)"
        val parsed = FilterParser.parse(text, "ublock-filters")
        assertEquals(2, parsed.ruleUnits)
        val catalog = FilterListCatalog("test", listOf(Fixture.entry("ublock-filters")))
        Fixture(catalog).use { fixture ->
            fixture.downloader.serve("https://lists.test/ublock-filters.txt", text)
            val budget = ListBudget(maxRulesPerList = 2)
            fun lists() = FilterLists(fixture.directory.file, fixture.store, fixture.downloader, listOf("en-US"), isMobile = true, catalog = catalog, clock = { fixture.clock.now }, scope = fixture.scope, budget = budget)
            lists().updateNow()
            val again = lists()
            again.loadCompiled()
            assertEquals(1, again.lastBuildStats.reused)
            assertEquals(0, again.lastBuildStats.parsed)
        }
    }

    @Test
    fun anExceptionWithAnArgumentForEveryCommaIsStillServedFromItsCache() = runBlocking {
        val text = "! Title: uBlock filters\nexample.com#@#+js(trusted-ra" + ",".repeat(9000) + ")"
        val parsed = FilterParser.parse(text, "ublock-filters")
        assertEquals(1, parsed.convertedLines)
        assertEquals(9001, parsed.scriptlets.bodies.single().size)
        val catalog = FilterListCatalog("test", listOf(Fixture.entry("ublock-filters")))
        Fixture(catalog).use { fixture ->
            fixture.downloader.serve("https://lists.test/ublock-filters.txt", text)
            fun lists() = FilterLists(fixture.directory.file, fixture.store, fixture.downloader, listOf("en-US"), isMobile = true, catalog = catalog, clock = { fixture.clock.now }, scope = fixture.scope)
            lists().updateNow()
            val again = lists()
            again.loadCompiled()
            assertEquals(1, again.lastBuildStats.reused)
            assertEquals(0, again.lastBuildStats.parsed)
        }
    }

    @Test
    fun eachSharedHostileValueIsRefusedOrReachesThePageAsData() {
        val hostile = sharedHostileStrings() + listOf("\u2028", "\u2029", "\u0000", "</script><script>globalThis.__ran=1</script>", "*/ globalThis.__ran = 1; /*", "\${globalThis.__ran = 1}", "`", "\\", "\"'", "\uFEFF", "\u202E", "a".repeat(4096))
        assertTrue("the shared list loaded", hostile.size > 50)
        val cases = ArrayList<Pair<String, ScriptletTable>>()
        var refused = 0
        for (text in hostile) {
            val quoted = text.replace("'", "\\'")
            for (line in listOf(
                "hostile.example##+js(trusted-replace-argument, Element.prototype.setAttribute, 1, 'x', condition, '$quoted')",
                "hostile.example##+js(trusted-replace-argument, $text, 1, x)",
                "$text##+js(trusted-replace-argument, Element.prototype.setAttribute, 1, x)",
                "hostile.example#@#+js($text)",
            )) {
                val table = FilterParser.parse(line, "ublock-filters").scriptlets
                assertTrue(line, table.isWellFormed)
                table.hosts.values.flatten().forEach { assertTrue(line, ScriptletTable.runs(table.bodies[it])) }
                table.hosts.keys.forEach { assertEquals(line, FilterParser.normalizeDomain(it), it) }
                if (!table.hasRules) {
                    refused++
                    continue
                }
                cases += line to table
            }
        }
        val conditions = cases.filter { it.first.contains(", condition, '") }
        assertTrue("most condition cases reach the page, not a vacuous pass: ${conditions.size}", conditions.size >= hostile.size / 2)
        val pages = cases.map { (_, table) ->
            val withControl = ScriptletTable().apply {
                merge(table)
                add(listOf("trusted-replace-argument", "Box", "0", "controlled"), listOf("hostile.example"))
            }
            Triple(withControl, table.hosts.keys.firstOrNull() ?: "hostile.example", listOf(probeText(table)))
        }
        val results = runPages(pages)
        cases.forEachIndexed { index, (line, table) ->
            val page = results.getJSONObject(index)
            assertFalse(line, page.getBoolean("ran"))
            val (withControl, host) = pages[index]
            val boxed = if (withControl.bodies(host).any { it[1] == "Box" }) "controlled" else "plain"
            assertEquals("the script ran and chose by hostname for $line", boxed, page.getString("boxed"))
            val condition = table.bodies.firstOrNull { it.size == 6 && it[4] == "condition" }?.get(5)
            if (condition != null && !condition.startsWith("/")) assertEquals("the condition stayed data for $line", "x", page.getJSONArray("probes").getString(0))
        }
        assertTrue(refused > 0)
    }

    private fun probeText(table: ScriptletTable): String =
        table.bodies.firstOrNull { it.size == 6 && it[4] == "condition" }?.get(5) ?: "probe"

    private fun runPages(pages: List<Triple<ScriptletTable, String, List<String>>>): JSONArray {
        TempDirectory().use { directory ->
            val input = JSONArray()
            pages.forEachIndexed { index, (table, host, probes) ->
                val script = File(directory.file, "page-$index.js").apply { writeText(table.script(ScriptletTable.source)!!, Charsets.UTF_8) }
                input.put(JSONObject().put("script", script.path).put("host", host).put("probes", JSONArray(probes)))
            }
            val inputs = File(directory.file, "pages.json").apply { writeText(input.toString(), Charsets.UTF_8) }
            val driver = File(directory.file, "driver.js").apply { writeText(PAGES_DRIVER, Charsets.UTF_8) }
            val output = File(directory.file, "out.json")
            return JSONArray(runNode(listOf("node", driver.path, inputs.path), output).trim())
        }
    }

    private fun sharedHostileStrings(): List<String> {
        var root: File? = File("").absoluteFile
        while (root != null && !File(root, "tools/checks/security/hostile-inputs.mjs").exists()) root = root.parentFile
        val module = File(root ?: error("the repo root was not found"), "tools/checks/security/hostile-inputs.mjs")
        TempDirectory().use { directory ->
            val output = File(directory.file, "hostile.json")
            val text = runNode(
                listOf("node", "--input-type=module", "-e", "const m = await import(process.argv[1]); console.log(JSON.stringify(m.HOSTILE_STRINGS.filter((v) => typeof v.value === 'string').map((v) => v.value)))", module.toURI().toString()),
                output,
            )
            val rows = JSONArray(text.trim())
            return List(rows.length()) { rows.getString(it) }
        }
    }

    private fun runNode(command: List<String>, output: File): String {
        val process = ProcessBuilder(command).redirectErrorStream(true).redirectOutput(output).start()
        if (!process.waitFor(60, TimeUnit.SECONDS)) {
            process.destroyForcibly()
            error("node did not finish within 60 s: ${command.take(2)}")
        }
        val text = output.readText()
        assertEquals(text, 0, process.exitValue())
        return text
    }

    private companion object {
        val PAGES_DRIVER = """
const vm = require("vm");
const fs = require("fs");
const pages = JSON.parse(fs.readFileSync(process.argv[2], "utf8"));
const results = pages.map(({ script, host, probes }) => {
  const context = { location: { hostname: host } };
  context.window = context;
  vm.createContext(context);
  vm.runInContext("globalThis.Element = class Element { setAttribute(name, value) { this.attributes = this.attributes || {}; this.attributes[name] = String(value); } getAttribute(name) { return (this.attributes || {})[name]; } }; globalThis.Box = class Box { constructor(value) { this.value = value; } };", context);
  vm.runInContext(fs.readFileSync(script, "utf8"), context);
  const page = vm.runInContext("(probes) => { const read = (value) => { const node = new Element(); node.setAttribute('data-x', value); return node.getAttribute('data-x'); }; return { boxed: new Box('plain').value, probes: probes.map(read), ran: globalThis.__ran !== undefined }; }", context);
  return page(probes);
});
console.log(JSON.stringify(results));
""".trimIndent()
    }
}
