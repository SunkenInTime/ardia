package com.ardia.phone

import java.io.File
import java.io.IOException
import java.nio.file.Files
import java.nio.file.LinkOption
import java.nio.file.NoSuchFileException
import java.nio.file.StandardCopyOption
import java.nio.file.attribute.BasicFileAttributes

object BrowserDatabaseFiles {
    private const val DATABASE = "browser.db"
    private val family = setOf(DATABASE, "$DATABASE-journal", "$DATABASE-wal", "$DATABASE-shm")
    private val plainStamp = Regex("[A-Za-z0-9_-]{1,128}")

    private fun recoveryReceipt(folder: File) = File(folder.parentFile, "SQLite-recovery-pending")

    fun recoveryPending(folder: File): Boolean = recoveryReceipt(folder).isFile

    fun acknowledgeRecovery(folder: File) {
        recoveryReceipt(folder).delete()
    }

    private fun staging(folder: File) = File(folder.parentFile, "${folder.name}-quarantining")

    @Synchronized
    fun settle(folder: File): String {
        finishQuarantine(folder, System.currentTimeMillis().toString())
        return folder.path
    }

    fun exists(folder: File): Boolean = try {
        val entry = Files.readAttributes(File(folder, DATABASE).toPath(), BasicFileAttributes::class.java, LinkOption.NOFOLLOW_LINKS)
        if (!entry.isRegularFile) throw IOException("Browser database is not a regular file")
        true
    } catch (_: NoSuchFileException) {
        false
    }

    @Synchronized
    fun setAside(folder: File, name: String, stamp: String): Boolean {
        if (name != DATABASE || !plainStamp.matches(stamp)) return false
        val pending = staging(folder)
        if (!pending.exists()) {
            if (!File(folder, DATABASE).isFile) return false
            move(folder, pending)
        }
        finishQuarantine(folder, stamp)
        return true
    }

    private fun finishQuarantine(folder: File, stamp: String) {
        val pending = staging(folder)
        if (!pending.exists()) return
        for (file in pending.listFiles() ?: throw IOException("Could not read quarantined database directory")) {
            if (file.name in family) continue
            if (!folder.isDirectory && !folder.mkdirs()) throw IOException("Could not restore database directory")
            move(file, unusedName(folder, file.name))
        }
        recoveryReceipt(folder).createNewFile()
        move(pending, unusedName(folder.parentFile!!, "$DATABASE.corrupt-$stamp"))
    }

    private fun move(from: File, to: File) {
        Files.move(from.toPath(), to.toPath(), StandardCopyOption.ATOMIC_MOVE)
    }

    private fun unusedName(folder: File, name: String): File {
        var candidate = File(folder, name)
        var suffix = 1
        while (candidate.exists()) candidate = File(folder, "$name-${++suffix}")
        return candidate
    }
}
