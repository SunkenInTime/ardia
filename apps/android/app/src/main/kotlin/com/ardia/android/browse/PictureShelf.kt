package com.ardia.android.browse

import com.ardia.mobile.ArchiveCursor
import com.ardia.mobile.Tab
import com.ardia.mobile.TabsSnapshot
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.OutputStream

internal class PictureShelf(private val folder: File, private val privateLimit: Int = PRIVATE_BYTES) {
    private val privates = LinkedHashMap<String, ByteArray>(16, 0.75f, true)
    private var clears = 0L

    fun clears(): Long = synchronized(privates) { clears }

    fun keep(id: String, isPrivate: Boolean, started: Long, isNewest: () -> Boolean, encode: (OutputStream) -> Boolean): String? =
        if (isPrivate) hold(id, started, isNewest, encode) else write(id, isNewest, encode)

    fun reader(id: String, file: String?): (() -> ByteArray?)? {
        val held = synchronized(privates) { privates[id] }
        if (held != null) return { held }
        val path = File(folder, File(file ?: return null).name)
        return { path.takeIf(File::isFile)?.let { runCatching(it::readBytes).getOrNull() } }
    }

    fun forgetHeld(id: String) = synchronized(privates) { privates.remove(id) }

    fun forgetAllHeld() = synchronized(privates) {
        clears += 1
        privates.clear()
    }

    fun deleteFile(id: String) = File(folder, nameOf(id)).delete()

    fun clear(): Boolean {
        forgetAllHeld()
        return folder.listFiles().orEmpty().map(File::delete).all { it }
    }

    suspend fun deleteUnowned(owned: suspend () -> Set<String>?): Int {
        val found = folder.listFiles().orEmpty()
        if (found.isEmpty()) return 0
        val names = owned() ?: return 0
        return found.count { file -> ownerOf(file.name) !in names && file.delete() }
    }

    private fun hold(id: String, started: Long, isNewest: () -> Boolean, encode: (OutputStream) -> Boolean): String? {
        val bytes = ByteArrayOutputStream()
        if (!runCatching { encode(bytes) }.getOrDefault(false)) return null
        synchronized(privates) {
            if (started != clears || !isNewest()) return null
            privates[id] = bytes.toByteArray()
            val oldest = privates.entries.iterator()
            var total = privates.values.sumOf { it.size }
            while (total > privateLimit && oldest.hasNext()) {
                total -= oldest.next().value.size
                oldest.remove()
            }
        }
        return nameOf(id)
    }

    private fun write(id: String, isNewest: () -> Boolean, encode: (OutputStream) -> Boolean): String? {
        val name = nameOf(id)
        val staged = File(folder, "$name$STAGED")
        val written = runCatching { staged.outputStream().use(encode) }.getOrDefault(false)
        if (!written || !isNewest() || !staged.renameTo(File(folder, name))) {
            staged.delete()
            return null
        }
        return name
    }

    companion object {
        const val PRIVATE_BYTES = 8 * 1024 * 1024
        private const val STAGED = ".partial"
        private const val ARCHIVE_PAGE = 100u
        private const val READS = 5

        private fun nameOf(id: String) = "$id.webp"

        private fun ownerOf(file: String) = file.removeSuffix(STAGED)

        suspend fun namesOf(tabs: () -> TabsSnapshot, archived: suspend (ArchiveCursor?, UInt) -> List<Tab>): Set<String>? {
            repeat(READS) {
                val before = tabs()
                val names = namesIn(before.open, archived)
                if (tabs().revision == before.revision) return names
            }
            return null
        }

        private suspend fun namesIn(open: List<Tab>, archived: suspend (ArchiveCursor?, UInt) -> List<Tab>): Set<String> {
            val names = mutableSetOf<String>()
            fun add(tab: Tab) {
                names += nameOf(tab.id)
                tab.snapshotFile?.let { names += File(it).name }
            }
            open.forEach(::add)
            var cursor: ArchiveCursor? = null
            do {
                val page = archived(cursor, ARCHIVE_PAGE)
                page.forEach(::add)
                cursor = page.lastOrNull()?.let { ArchiveCursor(it.archivedAtMs ?: 0L, it.id) }
            } while (page.size == ARCHIVE_PAGE.toInt())
            return names
        }
    }
}
