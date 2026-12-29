package com.ardia.android

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Test

class MainThreadPolicyTest {
    @Test
    fun onlyDebugBuildsWatchTheMainThread() {
        val sources = File("src").walkTopDown().filter { it.isFile && it.extension in setOf("kt", "java", "xml") }
        val users = sources.filter { file -> file.readText().let { "StrictMode" in it || "MainThreadPolicy" in it } }.map { it.path.split(File.separatorChar)[1] }.toSet()
        assertEquals(setOf("debug"), users.filterNot { it.startsWith("test") }.toSet())
    }
}
