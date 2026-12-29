package com.ardia.phone

import java.io.File
import java.nio.file.Files
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class BrowserDatabaseFilesTest {
    @Test
    fun aCorruptDatabaseIsSetAsideWithItsLogAndNothingOutsideTheFolderIsTouched() {
        val parent = Files.createTempDirectory("sqlite").toFile()
        val folder = File(parent, "SQLite").apply { mkdir() }
        for (name in listOf("browser.db", "browser.db-wal", "browser.db-shm")) File(folder, name).writeText(name)
        File(folder, "page-lab.db").writeText("lab")
        assertFalse(BrowserDatabaseFiles.setAside(folder, "../browser.db", "1"))
        assertFalse(BrowserDatabaseFiles.setAside(folder, "browser.db", "../1"))
        assertTrue(BrowserDatabaseFiles.setAside(folder, "browser.db", "42"))
        assertEquals(listOf("browser.db", "browser.db-shm", "browser.db-wal"), File(parent, "browser.db.corrupt-42").list()!!.sorted())
        assertEquals(listOf("page-lab.db"), folder.list()!!.sorted())
        assertFalse(BrowserDatabaseFiles.setAside(folder, "browser.db", "43"))
        parent.deleteRecursively()
    }

    @Test
    fun aPendingQuarantineStaysSeparateFromARecreatedDatabase() {
        val parent = Files.createTempDirectory("sqlite").toFile()
        try {
            val pending = File(parent, "SQLite-quarantining").apply { mkdir() }
            val folder = File(parent, "SQLite").apply { mkdir() }
            for (name in listOf("browser.db", "browser.db-wal", "browser.db-shm")) {
                File(pending, name).writeText("old")
                File(folder, name).writeText("new")
            }
            assertEquals(folder.path, BrowserDatabaseFiles.settle(folder))
            val kept = parent.listFiles()!!.single { it.name.startsWith("browser.db.corrupt-") }
            assertEquals(listOf("old", "old", "old"), kept.listFiles()!!.map { it.readText() })
            assertEquals(listOf("new", "new", "new"), folder.listFiles()!!.map { it.readText() })
            assertTrue(BrowserDatabaseFiles.recoveryPending(folder))
            BrowserDatabaseFiles.acknowledgeRecovery(folder)
            assertFalse(BrowserDatabaseFiles.recoveryPending(folder))
        } finally {
            parent.deleteRecursively()
        }
    }
}
