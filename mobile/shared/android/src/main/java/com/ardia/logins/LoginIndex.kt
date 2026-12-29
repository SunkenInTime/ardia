package com.ardia.logins

import com.ardia.sync.SyncedLoginOwner
import com.ardia.sync.SyncedProfile
import java.io.File
import java.io.FileNotFoundException
import java.io.FileOutputStream
import java.nio.ByteBuffer
import java.nio.channels.FileChannel
import java.nio.file.StandardOpenOption
import java.security.MessageDigest
import java.util.Base64
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json

data class LoginEntry(val id: String, val owner: String, val origin: LoginOrigin, val username: String, val profile: String?, val activation: String)

@Serializable
data class IndexRow(val id: String, val owner: String, val profile: String? = null, val origin: String, val username: String, val sealed: String)

@Serializable
data class StateFile(val format: Int = FORMAT, val activation: String, val connection: String, val serial: Long, val digest: String)

@Serializable
data class KeyFile(val format: Int = FORMAT, val activation: String, val connection: String, val wrapped: String)

@Serializable
data class IndexFile(val format: Int = FORMAT, val activation: String, val connection: String, val rows: List<IndexRow>)

const val FORMAT = 1

sealed interface Read<out T> {
    data object Absent : Read<Nothing>

    data object Unreadable : Read<Nothing>

    data object Malformed : Read<Nothing>

    data class Present<T>(val value: T) : Read<T>
}

class EligibleLogins(val rows: List<IndexRow>, val truncated: Boolean) {
    val digest: String = LoginRows.digest(rows)
}

object LoginRows {
    const val MOST_LOGINS = 5_000
    const val MOST_LOGIN_BYTES = 4 * 1024 * 1024
    const val LONGEST_SEALED = 8_192
    const val LONGEST_USERNAME_BYTES = 512
    const val LONGEST_PROFILE_ESCAPED_BYTES = 384
    const val LONGEST_OWNER_ESCAPED_BYTES = 128
    const val ROW_OVERHEAD = 640
    const val INDEX_HEADER_BYTES = 1_024
    const val MOST_INDEX_BYTES = MOST_LOGIN_BYTES.toLong() + MOST_LOGINS * ROW_OVERHEAD + INDEX_HEADER_BYTES
    private val BASE64 = Regex("^[A-Za-z0-9+/]+={0,2}$")
    private val ACTIVATION = Regex("^[A-Za-z0-9_-]{22}$")
    private val ID = Regex("^[A-Za-z0-9_-]{22}$")

    fun isSeal(sealed: String): Boolean = sealed.length in 4..LONGEST_SEALED && sealed.length % 4 == 0 && BASE64.matches(sealed)

    fun isActivation(text: String): Boolean = ACTIVATION.matches(text)

    fun escapedBytes(text: String): Int {
        var bytes = 0
        var i = 0
        while (i < text.length) {
            val unit = text[i].code
            bytes += when {
                unit == 0x22 || unit == 0x5c || unit == 0x2f -> 2
                unit < 0x20 || unit == 0x2028 || unit == 0x2029 -> 6
                unit < 0x80 -> 1
                unit < 0x800 -> 2
                unit in 0xd800..0xdbff && i + 1 < text.length && (text[i + 1].code and 0xfc00) == 0xdc00 -> {
                    i += 1
                    4
                }
                unit in 0xd800..0xdfff -> 6
                else -> 3
            }
            i += 1
        }
        return bytes
    }

    fun charge(row: IndexRow): Int = escapedBytes(row.origin) + escapedBytes(row.username) + escapedBytes(row.sealed)

    fun recordId(owner: String, origin: String, username: String): String =
        Base64.getUrlEncoder().withoutPadding().encodeToString(sha256(lengthPrefixed("ardia-login-id/2", owner, origin, username)).copyOf(16))

    fun profileName(owner: String, profiles: List<SyncedProfile>): String? =
        (profiles.firstOrNull { it.syncId == owner } ?: profiles.firstOrNull { (it.loginsOwner ?: it.syncId) == owner })?.name?.takeIf(::isProfile)

    fun isProfile(name: String): Boolean = LoginOrigin.isProfileName(name) && escapedBytes(name) <= LONGEST_PROFILE_ESCAPED_BYTES

    fun valid(row: IndexRow): Boolean {
        val origin = LoginOrigin.parse(row.origin) ?: return false
        if (origin.serialized != row.origin) return false
        if (escapedBytes(row.owner) > LONGEST_OWNER_ESCAPED_BYTES) return false
        if (!ID.matches(row.id) || row.id != recordId(row.owner, row.origin, row.username)) return false
        if (escapedBytes(row.username) > LONGEST_USERNAME_BYTES) return false
        if (row.profile != null && !isProfile(row.profile)) return false
        return isSeal(row.sealed)
    }

    fun eligible(owners: List<SyncedLoginOwner>, profiles: List<SyncedProfile>, truncatedUpstream: Boolean): EligibleLogins {
        val rows = ArrayList<IndexRow>()
        val seen = HashSet<String>()
        var bytes = 0L
        var truncated = truncatedUpstream
        for (owner in owners.distinctBy { it.owner }.sortedBy { it.owner }) {
            val profile = profileName(owner.owner, profiles)
            for (login in owner.logins.sortedWith(compareBy({ it.origin }, { it.username }))) {
                val row = IndexRow(recordId(owner.owner, login.origin, login.username), owner.owner, profile, login.origin, login.username, login.sealed)
                if (!valid(row) || !seen.add(row.id)) continue
                val cost = charge(row)
                if (rows.size >= MOST_LOGINS || bytes + cost > MOST_LOGIN_BYTES) {
                    truncated = true
                    continue
                }
                bytes += cost
                rows += row
            }
        }
        return EligibleLogins(rows, truncated)
    }

    fun within(rows: List<IndexRow>): Boolean {
        if (rows.size > MOST_LOGINS) return false
        var bytes = 0L
        val ids = HashSet<String>()
        for (row in rows) {
            if (!valid(row) || !ids.add(row.id)) return false
            bytes += charge(row)
            if (bytes > MOST_LOGIN_BYTES) return false
        }
        return true
    }

    fun digest(rows: List<IndexRow>): String {
        val sha = MessageDigest.getInstance("SHA-256")
        for (row in rows) sha.update(lengthPrefixed("ardia-login-row/2", row.id, row.owner, row.profile ?: "", row.origin, row.username, row.sealed))
        return Base64.getUrlEncoder().withoutPadding().encodeToString(sha.digest())
    }

    fun binding(activation: String, connection: String): ByteArray = sha256(lengthPrefixed("ardia-login-key/2", activation, connection))

    private fun sha256(bytes: ByteArray): ByteArray = MessageDigest.getInstance("SHA-256").digest(bytes)

    private fun lengthPrefixed(vararg parts: String): ByteArray {
        val out = java.io.ByteArrayOutputStream()
        for (part in parts) {
            val units = ByteBuffer.allocate(part.length * 2)
            for (unit in part) units.putChar(unit)
            out.write(ByteBuffer.allocate(4).putInt(part.length).array())
            out.write(units.array())
        }
        return out.toByteArray()
    }
}

open class LoginFiles(val directory: File) {
    private val json = Json { ignoreUnknownKeys = false; explicitNulls = false; encodeDefaults = true }

    fun readState(): Read<StateFile> = read(STATE, MOST_SMALL_BYTES) { json.decodeFromString(StateFile.serializer(), it) }

    fun readKey(): Read<KeyFile> = read(KEY, MOST_SMALL_BYTES) { json.decodeFromString(KeyFile.serializer(), it) }

    fun readIndex(): Read<IndexFile> = read(INDEX, MOST_INDEX_BYTES) { json.decodeFromString(IndexFile.serializer(), it) }

    fun writeState(state: StateFile): Boolean = write(STATE, json.encodeToString(StateFile.serializer(), state))

    fun writeKey(key: KeyFile): Boolean = write(KEY, json.encodeToString(KeyFile.serializer(), key))

    fun writeIndex(index: IndexFile): Boolean {
        val text = escapeLoneSurrogates(json.encodeToString(IndexFile.serializer(), index))
        val bytes = text.toByteArray(Charsets.UTF_8)
        if (bytes.size > MOST_INDEX_BYTES) return false
        return writeBytes(File(directory, INDEX), bytes)
    }

    fun leftovers(): Boolean? = try {
        val names = directory.list() ?: if (directory.exists()) null else emptyArray()
        names?.isNotEmpty()
    } catch (error: SecurityException) {
        null
    }

    fun deleteState(): Boolean = delete(File(directory, STATE)) && syncDirectory()

    open fun deleteAll(): Boolean {
        val gone = listOf(STATE, KEY, INDEX).map { name -> delete(File(directory, name)) }.all { it }
        val others = (directory.listFiles() ?: emptyArray()).map(::delete).all { it }
        val synced = syncDirectory()
        return gone && others && synced && (directory.list()?.isEmpty() ?: !directory.exists())
    }

    protected open fun delete(file: File): Boolean = try {
        java.nio.file.Files.deleteIfExists(file.toPath())
        true
    } catch (error: java.io.IOException) {
        false
    } catch (error: SecurityException) {
        false
    }

    protected open fun writeBytes(target: File, bytes: ByteArray): Boolean {
        val partial = File(directory, "${target.name}.partial")
        return try {
            if (!directory.isDirectory && !directory.mkdirs()) return false
            FileOutputStream(partial).use { out ->
                out.write(bytes)
                out.fd.sync()
            }
            if (partial.renameTo(target)) syncDirectory() else partial.delete().let { false }
        } catch (error: java.io.IOException) {
            partial.delete()
            false
        }
    }

    private fun write(name: String, text: String): Boolean = writeBytes(File(directory, name), text.toByteArray(Charsets.UTF_8))

    private fun syncDirectory(): Boolean = try {
        if (directory.isDirectory) FileChannel.open(directory.toPath(), StandardOpenOption.READ).use { it.force(true) }
        true
    } catch (error: java.io.IOException) {
        false
    }

    protected open fun readBytes(file: File, most: Long): ByteArray? {
        val path = file.toPath()
        val attributes = java.nio.file.Files.readAttributes(path, java.nio.file.attribute.BasicFileAttributes::class.java, java.nio.file.LinkOption.NOFOLLOW_LINKS)
        if (!attributes.isRegularFile) return null
        java.nio.file.Files.newByteChannel(path, StandardOpenOption.READ, java.nio.file.LinkOption.NOFOLLOW_LINKS).use { channel ->
            val size = channel.size()
            if (size > most) return null
            val buffer = ByteBuffer.allocate(size.toInt())
            while (buffer.hasRemaining()) if (channel.read(buffer) < 0) break
            if (channel.read(ByteBuffer.allocate(1)) > 0) return null
            return buffer.array().copyOf(buffer.position())
        }
    }

    private fun <T> read(name: String, most: Long, decode: (String) -> T): Read<T> {
        val file = File(directory, name)
        val bytes = try {
            readBytes(file, most) ?: return Read.Malformed
        } catch (missing: FileNotFoundException) {
            return Read.Absent
        } catch (missing: java.nio.file.NoSuchFileException) {
            return Read.Absent
        } catch (loop: java.nio.file.FileSystemLoopException) {
            return Read.Malformed
        } catch (error: java.io.IOException) {
            return Read.Unreadable
        } catch (error: SecurityException) {
            return Read.Unreadable
        }
        return try {
            Read.Present(decode(bytes.toString(Charsets.UTF_8)))
        } catch (error: Exception) {
            Read.Malformed
        }
    }

    companion object {
        fun escapeLoneSurrogates(text: String): String {
            if (text.none { Character.isSurrogate(it) }) return text
            val out = StringBuilder(text.length + 16)
            var i = 0
            while (i < text.length) {
                val char = text[i]
                if (Character.isHighSurrogate(char) && i + 1 < text.length && Character.isLowSurrogate(text[i + 1])) {
                    out.append(char).append(text[i + 1])
                    i += 2
                    continue
                }
                if (Character.isSurrogate(char)) out.append("\\u").append(String.format("%04x", char.code)) else out.append(char)
                i += 1
            }
            return out.toString()
        }

        const val STATE = "state"
        const val KEY = "key"
        const val INDEX = "index"
        const val MOST_SMALL_BYTES = 16L * 1024
        const val MOST_INDEX_BYTES = LoginRows.MOST_INDEX_BYTES
    }
}
