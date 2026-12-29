package com.ardia.sync

import com.ardia.sync.core.Base32
import com.ardia.sync.core.SyncKeys
import com.ardia.sync.core.SyncReadDeferred
import com.ardia.sync.core.SyncReadTimedOut
import com.ardia.sync.core.SyncStorage
import com.ardia.sync.core.SyncStorageUnavailable
import java.io.IOException
import java.util.concurrent.CancellationException

internal class GoogleDriveSyncStorage(
    private val drive: GoogleDriveClient,
    private val now: () -> Long = System::currentTimeMillis,
    private val readsPerCycle: Int = 24,
) : SyncStorage, CoordinatedStorage {
    override val name = "Google Drive"
    override var timedOut = false
        private set
    private val scopes = mutableMapOf<List<String>, Map<String, List<GoogleDriveClient.Entry>>>()
    private data class ChainMarkers(val present: Set<String>, val deleted: Set<String>)

    private var root: ChainMarkers? = null
    private val lastRead = mutableMapOf<List<String>, String>()
    private val lastRecoveryRead = mutableMapOf<List<String>, String>()
    private val waitingScopes = linkedSetOf<List<String>>()
    private val rejectedCopies = linkedMapOf<GoogleDriveClient.Entry, Long>()
    private var preferredScope: List<String>? = null
    private var reads = 0
    private var bytes = 0L

    private var recovering = false
    private var recoveryReads = 0
    private var recoveryBytes = 0L

    override fun <T> recoveryRead(read: () -> T): T {
        recovering = true
        try {
            if (drive.isCancelled) throw CancellationException()
            return drive.recoveryRead(read).also { if (drive.isCancelled) throw CancellationException() }
        } catch (problem: SyncStorageUnavailable) {
            if (drive.isCancelled) throw CancellationException().also { it.initCause(problem) }
            throw problem
        } finally {
            recovering = false
        }
    }

    override fun resume() {
        drive.resume()
        scopes.clear()
        root = null
        preferredScope = waitingScopes.firstOrNull()?.also { waitingScopes.remove(it) }
        val time = System.nanoTime()
        rejectedCopies.entries.removeAll { it.value <= time }
        reads = 0
        bytes = 0
        recoveryReads = 0
        recoveryBytes = 0
        timedOut = false
    }

    override fun cancelAll() = drive.cancel()

    override fun names(path: List<String>): List<String>? = usingDrive {
        when (path.size) {
            0 -> markers().present.sorted()
            1 -> if (!isDirectory(path)) null else drive.list("${key(path)}.", prefix = true)
                .filter { it.name.endsWith(".scope") && it.size == 0L }
                .map { it.name.removePrefix("${key(path)}.").removeSuffix(".scope") }
                .distinct().sorted()
            2 -> {
                val entries = scope(path, refresh = true)
                if (!entries.containsKey(SCOPE_MARKER) && entries.isEmpty()) null
                else entries.keys.filter { it != SCOPE_MARKER }.sorted()
            }
            else -> null
        }
    }

    override fun isDirectory(path: List<String>): Boolean = usingDrive {
        when (path.size) {
            0 -> true
            1 -> path.single() in markers().present
            2 -> isDirectory(path.take(1)) && scope(path).isNotEmpty()
            else -> false
        }
    }

    override fun makeDirectory(path: List<String>) = usingDrive {
        if (path.isEmpty()) return@usingDrive
        require(path.size <= 2)
        val chain = path.take(1)
        if (path.size == 1) {
            if (drive.list(rootMarker(chain.single(), "deleted"), prefix = false).any { it.size == 0L }) throw unavailableChain()
            if (!isDirectory(chain)) {
                drive.create(rootMarker(chain.single(), "chain"), byteArrayOf())
                root = null
            }
        } else {
            if (!isDirectory(chain)) throw unavailableChain()
            if (scope(path)[SCOPE_MARKER].isNullOrEmpty()) {
                drive.create("${key(path)}.scope", byteArrayOf())
                scopes.remove(path)
            }
        }
    }

    override fun removeTree(path: List<String>) = usingDrive {
        require(path.size in 1..2)
        val prefix = "${key(path)}."
        val entries = drive.list(prefix, prefix = true)
        if (path.size == 1) {
            val deleted = rootMarker(path.single(), "deleted")
            if (drive.list(deleted, prefix = false).none { it.size == 0L }) drive.create(deleted, byteArrayOf())
        }
        entries.sortedBy { if (it.name.endsWith(".scope")) 1 else 0 }.forEach(drive::delete)
        if (path.size == 1) drive.list(rootMarker(path.single(), "chain"), prefix = false).forEach(drive::delete)
        root = null
        scopes.keys.removeAll { it.take(path.size) == path }
        Unit
    }

    override fun readOrder(path: List<String>, names: List<String>): List<String> {
        val ordered = names.sorted()
        val last = (if (recovering) lastRecoveryRead else lastRead)[path] ?: return ordered
        val start = ordered.indexOfFirst { it > last }
        return if (start <= 0) ordered else ordered.drop(start) + ordered.take(start)
    }

    override fun read(path: List<String>): ByteArray = readOpened(path) { it }

    override fun finishRead(path: List<String>) {
        if (!recovering && preferredScope == path) preferredScope = null
    }

    override fun <T> readOpened(path: List<String>, open: (ByteArray) -> T): T = usingDrive {
        val name = fileKey(path)
        val parent = path.dropLast(1)
        val candidates = scope(parent)[path.last()].orEmpty()
        if (candidates.isNotEmpty() && candidates.all(::rejected)) throw damagedFile()
        for (entries in sequenceOf(candidates, null)) {
            if (entries == null && !drive.hasReadTime()) deferRead(parent)
            for (entry in entries ?: recoveryDownload(parent) { drive.list(name, prefix = false) }) {
                if (rejected(entry)) continue
                admitRead(parent, path.last(), entry.size)
                val sealed = recoveryDownload(parent) { drive.download(entry) }
                if (sealed != null) {
                    try {
                        return@usingDrive open(sealed)
                    } catch (error: SyncKeys.Failure) {
                    }
                }
                if (rejectedCopies.size == 4096) rejectedCopies.remove(rejectedCopies.keys.first())
                rejectedCopies[entry] = System.nanoTime() + 300_000_000_000L
            }
        }
        throw damagedFile()
    }

    private inline fun <T> recoveryDownload(scope: List<String>, read: () -> T): T = try {
        read()
    } catch (timeout: SyncReadTimedOut) {
        if (!recovering || drive.isCancelled) throw timeout
        deferRead(scope)
    }

    private fun admitRead(scope: List<String>, name: String, size: Long) {
        val downloadBytes = size.coerceIn(0, GoogleDriveClient.MAX_MEDIA_BYTES.toLong())
        if (!drive.hasReadTime()) deferRead(scope)
        if (recovering) {
            if (recoveryReads >= RECOVERY_READS_PER_CYCLE || recoveryBytes >= GoogleDriveClient.MAX_MEDIA_BYTES) deferRead(scope)
            recoveryReads++
            recoveryBytes += downloadBytes
            lastRecoveryRead[scope] = name
        } else {
            if (preferredScope?.let { it != scope } == true || reads >= readsPerCycle ||
                bytes >= GoogleDriveClient.MAX_MEDIA_BYTES
            ) deferRead(scope)
            reads++
            bytes += downloadBytes
            lastRead[scope] = name
        }
    }

    private fun deferRead(scope: List<String>): Nothing {
        if (!recovering) waitingScopes.add(scope)
        throw SyncReadDeferred()
    }

    private fun rejected(entry: GoogleDriveClient.Entry): Boolean = rejectedCopies[entry]?.let { it > System.nanoTime() } == true

    private fun damagedFile() = IOException("The sealed Google Drive file couldn't be opened.")

    override fun write(path: List<String>, bytes: ByteArray) = write(path, bytes) {}

    override fun write(path: List<String>, bytes: ByteArray, beforePublish: () -> Unit) = usingDrive {
        val name = fileKey(path)
        if (!isDirectory(path.take(1))) throw unavailableChain()
        drive.create(name, bytes, beforePublish)
        scopes.remove(path.dropLast(1))
        Unit
    }

    override fun remove(path: List<String>): Boolean = usingDrive {
        if (!isFile(path)) return@usingDrive false
        val entries = drive.list(fileKey(path), prefix = false)
        entries.forEach(drive::delete)
        scopes.remove(path.dropLast(1))
        entries.isNotEmpty()
    }

    override fun ageMillis(path: List<String>): Long? = usingDrive {
        if (!isFile(path)) return@usingDrive null
        val entries = scopes[path.dropLast(1)]?.get(path.last()) ?: drive.list(fileKey(path), prefix = false)
        entries.maxOfOrNull { it.modifiedAt }?.let { (now() - it).coerceAtLeast(0L) }
    }

    fun chainStatus(chain: String): String = usingDrive {
        val state = markers()
        when (chain) {
            in state.deleted -> "missing"
            in state.present -> "ok"
            else -> "unavailable"
        }
    }

    private fun markers(): ChainMarkers = root ?: run {
        val markers = drive.list(GoogleDriveClient.ROOT, prefix = true)
            .filter { it.size == 0L }
        val deleted = markers.filter { it.name.endsWith(".deleted") }.mapTo(hashSetOf()) { chainTag(it.name) }
        val present = markers.asSequence().filter { it.name.endsWith(".chain") }.map { chainTag(it.name) }
            .filterNot { it in deleted }.toSet()
        ChainMarkers(present, deleted).also { root = it }
    }

    private fun chainTag(name: String): String = name.removePrefix(GoogleDriveClient.ROOT).substringBefore('.')

    private fun rootMarker(chain: String, kind: String): String {
        require(Base32.isTag(chain))
        return "${GoogleDriveClient.ROOT}$chain.$kind"
    }

    private fun scope(path: List<String>, refresh: Boolean = false): Map<String, List<GoogleDriveClient.Entry>> {
        require(path.size == 2)
        if (!refresh) scopes[path]?.let { return it }
        val prefix = "${key(path)}."
        return drive.list(prefix, prefix = true).filter { it.name.endsWith(".nns") || it.name == prefix + SCOPE_MARKER && it.size == 0L }
            .groupBy { it.name.removePrefix(prefix) }.also { scopes[path] = it }
    }

    private fun key(path: List<String>): String {
        require(path.size in 1..2 && path.all(Base32::isTag))
        return GoogleDriveClient.PREFIX + path.joinToString(".")
    }

    private fun fileKey(path: List<String>): String {
        require(isFile(path))
        return "${key(path.take(2))}.${path.last()}"
    }

    private fun isFile(path: List<String>): Boolean = path.size == 3 && path.take(2).all(Base32::isTag) &&
        path[2].endsWith(".nns") && Base32.isTag(path[2].removeSuffix(".nns"))

    private inline fun <T> usingDrive(block: () -> T): T = try {
        block()
    } catch (problem: SyncStorageUnavailable) {
        if (!recovering) timedOut = true
        throw problem
    }

    private fun unavailableChain() = SyncStorageUnavailable("The Google Drive sync chain is unavailable.")

    private companion object {
        const val RECOVERY_READS_PER_CYCLE = 8
        const val SCOPE_MARKER = "scope"
    }
}
