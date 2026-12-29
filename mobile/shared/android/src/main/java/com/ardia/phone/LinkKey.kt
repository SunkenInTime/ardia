package com.ardia.phone

import android.content.Context
import java.io.File
import java.io.IOException
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.security.MessageDigest
import java.security.SecureRandom

object LinkKey {
    const val EXTRA = "com.ardia.LINK_KEY"
    private const val FILE_NAME = "link-key"
    private const val BYTES = 32

    @Volatile
    private var cached: String? = null

    fun of(context: Context): String? = cached ?: synchronized(this) {
        cached ?: keyOrNull { readOrCreate(context.noBackupFilesDir) }.also { cached = it }
    }

    fun stored(directory: File): String? = keyOrNull { readOrCreate(directory) }

    private inline fun keyOrNull(load: () -> String?): String? = try {
        load()
    } catch (_: IOException) {
        null
    } catch (_: SecurityException) {
        null
    }

    private fun readOrCreate(directory: File): String? {
        val file = File(directory, FILE_NAME)
        read(file)?.let { return it }
        directory.mkdirs()
        val fresh = ByteArray(BYTES).also(SecureRandom()::nextBytes).joinToString("") { "%02x".format(it) }
        val staged = File.createTempFile(".$FILE_NAME", null, directory)
        try {
            staged.writeText(fresh)
            Files.move(staged.toPath(), file.toPath(), StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING)
        } finally {
            staged.delete()
        }
        return read(file)
    }

    fun matches(given: String?, key: String?): Boolean {
        if (given == null || key == null) return false
        return MessageDigest.isEqual(given.toByteArray(Charsets.US_ASCII), key.toByteArray(Charsets.US_ASCII))
    }

    private fun read(file: File): String? = runCatching { file.readText() }.getOrNull()
        ?.takeIf { it.length == BYTES * 2 && it.all { char -> char in '0'..'9' || char in 'a'..'f' } }
}
