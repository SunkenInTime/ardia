package com.ardia.phone

import java.io.File
import java.nio.file.Files
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class LinkKeyTest {
    private fun folder(): File = Files.createTempDirectory("link-key").toFile().apply { deleteOnExit() }

    @Test
    fun theKeyIsMadeOnceAndReadBackTheSame() {
        val folder = folder()
        val key = LinkKey.stored(folder)
        assertEquals(64, key?.length)
        assertEquals(key, LinkKey.stored(folder))
        assertEquals(listOf("link-key"), folder.list()!!.toList())
    }

    @Test
    fun aDamagedKeyFileIsReplacedNotTrusted() {
        val folder = folder()
        File(folder, "link-key").writeText("guess")
        val key = LinkKey.stored(folder)
        assertNotEquals("guess", key)
        assertEquals(key, LinkKey.stored(folder))
    }

    @Test
    fun unavailableStorageFailsClosed() {
        val blocked = File(folder(), "not-a-directory").apply { writeText("blocked") }
        val missingKey = LinkKey.stored(blocked)
        assertNull(missingKey)
        assertFalse(LinkKey.matches("ab".repeat(32), missingKey))
    }

    @Test
    fun onlyTheExactKeyMatches() {
        val key = "ab".repeat(32)
        assertTrue(LinkKey.matches(key, key))
        assertFalse(LinkKey.matches("ab".repeat(31) + "ac", key))
        assertFalse(LinkKey.matches("", key))
        assertFalse(LinkKey.matches(null, key))
        assertFalse(LinkKey.matches(key, null))
    }
}
