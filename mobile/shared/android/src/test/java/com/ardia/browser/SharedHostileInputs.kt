package com.ardia.browser

import java.io.File
import java.util.concurrent.TimeUnit
import org.json.JSONArray
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue

object SharedHostileInputs {
    fun hasLoneSurrogate(text: String): Boolean {
        var index = 0
        while (index < text.length) {
            val char = text[index]
            if (Character.isHighSurrogate(char) && index + 1 < text.length && Character.isLowSurrogate(text[index + 1])) {
                index += 2
                continue
            }
            if (Character.isSurrogate(char)) return true
            index += 1
        }
        return false
    }

    fun strings(): List<Pair<String, String>> = rows("m.HOSTILE_STRINGS.map((v) => [v.id, v.value])")

    fun jsonValues(): List<Pair<String, String>> = rows("m.HOSTILE_VALUES.map((v) => [v.id, JSON.stringify(v.value) ?? \"null\"])")

    private fun rows(expression: String): List<Pair<String, String>> {
        var root: File? = File("").absoluteFile
        while (root != null && !File(root, "tools/checks/security/hostile-inputs.mjs").exists()) root = root.parentFile
        val module = File(root ?: error("the repo root was not found"), "tools/checks/security/hostile-inputs.mjs")
        val builder = ProcessBuilder(
            "node",
            "--input-type=module",
            "-e",
            "const m = await import(process.argv[1]); console.log(JSON.stringify($expression))",
            module.toURI().toString(),
        )
        val captured = File.createTempFile("hostile-inputs", ".json").apply { deleteOnExit() }
        val process = builder.redirectErrorStream(true).redirectOutput(captured).start()
        val finished = process.waitFor(30, TimeUnit.SECONDS)
        if (!finished) process.destroyForcibly()
        val output = captured.readText()
        captured.delete()
        assertTrue("node finished", finished)
        assertEquals(output, 0, process.exitValue())
        val rows = JSONArray(output.trim())
        return (0 until rows.length()).map { rows.getJSONArray(it).let { row -> row.getString(0) to row.getString(1) } }
    }
}
