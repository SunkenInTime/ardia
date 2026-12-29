package com.ardia.sync

import com.ardia.shared.ScriptEngine
import com.ardia.sync.core.SyncKeys
import com.ardia.sync.core.SyncReadTimedOut
import com.ardia.sync.core.SyncStorage
import com.ardia.sync.core.SyncVault
import java.util.concurrent.CancellationException
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.builtins.MapSerializer
import kotlinx.serialization.builtins.serializer
import kotlinx.serialization.encodeToString

class SyncHost(
    val device: String,
    val files: SyncFiles,
    val keys: SyncKeys,
    storage: SyncStorage,
    private val now: () -> Long = System::currentTimeMillis,
) {
    @Volatile
    var vault = SyncVault(storage, keys)
        private set
    var journal = SyncJournal()
    var chainSeen = false
    var timedOut = false
    var recoveryCancellation: CancellationException? = null
        private set

    val coordination: CoordinatedStorage? get() = vault.storage as? CoordinatedStorage

    fun use(storage: SyncStorage) {
        vault = SyncVault(storage, keys)
        chainSeen = storage is GoogleDriveSyncStorage
    }

    @Serializable
    private data class Listing(val files: List<File>, val pending: List<String>, val damaged: List<Damaged>, val present: List<String>) {
        @Serializable
        data class File(val id: String, val payload: String)

        @Serializable
        data class Damaged(val id: String, val age: Double)
    }

    fun beginCycle() {
        coordination?.resume()
        timedOut = false
        recoveryCancellation = null
    }

    fun register(script: ScriptEngine) {
        script.register("chainStatus") { chainStatus() }
        script.register("read") { args -> read(args.at(0), decodeList(args.at(1)), args.getOrNull(2) == "recovery") }
        script.register("write") { args ->
            vault.write(args.at(0), args.at(1).toByteArray(), args.getOrNull(2)?.toLongOrNull(), now).orEmpty()
        }
        script.register("remove") { args ->
            vault.remove(args.at(0), decodeList(args.at(1)))
            ""
        }
        script.register("persistJournal") { args -> persistJournal(args.at(0), decodeList(args.at(1))) }
        script.register("saveState") { args -> saveState(args.at(0), syncJson.decodeFromString(MapSerializer(String.serializer(), Int.serializer()), args.at(1))) }
    }

    fun chainStatus(): String {
        val names = try {
            val drive = vault.storage as? GoogleDriveSyncStorage
            if (drive != null) {
                val status = drive.chainStatus(vault.chain)
                if (status == "ok") chainSeen = true
                return status
            }
            vault.storage.names(emptyList())
        } catch (error: Exception) {
            null
        }
        if (names == null) {
            if (coordination?.timedOut == true) timedOut = true
            return "unavailable"
        }
        if (vault.chain in names) {
            chainSeen = true
            return "ok"
        }
        return if (chainSeen || names.any { it != ".DS_Store" }) "missing" else "unavailable"
    }

    internal fun read(scope: String, known: List<String>, recovering: Boolean): String {
        val storage = coordination
        val listing = if (recovering) {
            try {
                val read = { vault.read(scope, known.toSet(), recovering = true) }
                if (storage == null) read() else storage.recoveryRead(read)
            } catch (cancelled: CancellationException) {
                recoveryCancellation = cancelled
                return """{"error":"AbortError"}"""
            } catch (timeout: SyncReadTimedOut) {
                return """{"error":"TimeoutError"}"""
            }
        } else vault.read(scope, known.toSet())
        if (coordination?.timedOut == true) {
            timedOut = true
            throw SyncStorageTimedOut()
        }
        return listingJson(listing)
    }

    private fun persistJournal(scope: String, batches: List<String>): String {
        val next = journal.adding(scope, batches)
        files.writeSealed(syncJson.encodeToString(next).toByteArray(), files.journalFile, keys, SyncFiles.JOURNAL_FILE)
        journal = next
        return "ok"
    }

    private fun saveState(state: String, seqs: Map<String, Int>): String {
        try {
            files.writeSealed(state.toByteArray(), files.stateFile, keys, SyncFiles.STATE_FILE)
        } catch (error: Exception) {
            return "failed"
        }
        files.clearFresh(device)
        val next = journal.pruned(seqs)
        if (next != journal) {
            if (next.entries.isEmpty()) {
                files.journalFile.delete()
            } else {
                runCatching { files.writeSealed(syncJson.encodeToString(next).toByteArray(), files.journalFile, keys, SyncFiles.JOURNAL_FILE) }
            }
            journal = next
        }
        return "ok"
    }

    companion object {
        fun listingJson(listing: SyncVault.Listing): String = syncJson.encodeToString(
            Listing(
                files = listing.files.map { Listing.File(it.id, String(it.payload, Charsets.UTF_8)) },
                pending = listing.pending,
                damaged = listing.damaged.map { Listing.Damaged(it.id, it.ageMillis.toDouble()) },
                present = listing.present,
            ),
        )

        fun decodeList(json: String): List<String> = syncJson.decodeFromString(ListSerializer(String.serializer()), json)

        private fun List<String>.at(index: Int): String = getOrNull(index) ?: throw IllegalArgumentException("missing argument $index")
    }
}
