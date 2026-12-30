package com.ardia.android.sync

import android.content.pm.ProviderInfo
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import android.os.Bundle
import android.os.CancellationSignal
import android.os.ParcelFileDescriptor
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import android.provider.DocumentsProvider
import com.ardia.mobile.SyncFolderException
import java.io.File
import java.io.FileNotFoundException
import java.nio.file.Files
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class DocumentSyncFolderTest {
    private val device = Files.createTempDirectory("uploading-folder").toFile()
    private val sealed = ByteArray(3000) { (it * 7).toByte() }

    @After
    fun removeFiles() {
        device.deleteRecursively()
    }

    private fun folder(authority: String, cloud: UploadingFolder.Cloud, timeoutMs: Long = DocumentSyncFolder.DEFAULT_TIMEOUT_MS): DocumentSyncFolder {
        val info = ProviderInfo().apply {
            this.authority = authority
            exported = true
            grantUriPermissions = true
            readPermission = android.Manifest.permission.MANAGE_DOCUMENTS
            writePermission = android.Manifest.permission.MANAGE_DOCUMENTS
        }
        Robolectric.buildContentProvider(UploadingFolder::class.java).create(info).get().cloud = cloud
        val tree = DocumentsContract.buildTreeDocumentUri(authority, UploadingFolder.ROOT).toString()
        return DocumentSyncFolder(RuntimeEnvironment.getApplication().contentResolver, SyncFolderPlace(tree, null, "Sync"), timeoutMs, pause = {})
    }

    private fun awaitThroughInterrupts(latch: CountDownLatch) {
        while (true) {
            try {
                assertTrue(latch.await(30, TimeUnit.SECONDS))
                return
            } catch (interrupted: InterruptedException) {
                continue
            }
        }
    }

    private fun awaitWorkers() {
        val until = System.nanoTime() + 10_000_000_000
        while (System.nanoTime() < until) {
            val busy = Thread.getAllStackTraces().any { (thread, stack) ->
                thread.name == "ardia-sync-folder" && stack.any { it.className.startsWith("com.ardia.android.sync.") }
            }
            if (!busy) return
            Thread.sleep(2)
        }
        throw AssertionError("a worker never finished")
    }

    private fun cloud(notedAfter: Int, uploadedAfter: Int, sizes: Boolean = true) =
        UploadingFolder.Cloud(File(device, "$notedAfter-$uploadedAfter-$sizes").apply { mkdirs() }, notedAfter, uploadedAfter, sizes)

    @Test
    fun anUnreadableCurrentFolderBlocksTheOlderFolderUntilAccessReturns() {
        val cloud = cloud(0, 0)
        val current = "Ardia Sync"
        val legacy = "Netnyahoo Sync"
        val tag = "zseyjilvl6xq2alynk5nzp5suy"
        var readable = false
        cloud.folders = { parent ->
            when (parent) {
                UploadingFolder.ROOT -> listOf(legacy, current)
                current -> if (readable) listOf(tag) else throw SecurityException("offline")
                legacy -> listOf(tag)
                else -> emptyList()
            }
        }
        folder(NEXTCLOUD, cloud)
        val tree = DocumentsContract.buildTreeDocumentUri(NEXTCLOUD, UploadingFolder.ROOT).toString()
        val resolver = RuntimeEnvironment.getApplication().contentResolver
        assertEquals(null, DocumentSyncFolder.locate(resolver, tree))
        readable = true
        assertEquals(current, DocumentSyncFolder.locate(resolver, tree)?.subfolder)
        cloud.folders = { parent ->
            when (parent) {
                UploadingFolder.ROOT -> listOf(current, legacy)
                legacy -> listOf(tag)
                else -> emptyList()
            }
        }
        assertEquals(legacy, DocumentSyncFolder.locate(resolver, tree)?.subfolder)
    }

    @Test
    fun aFolderThatUploadsLaterEndsUpWithTheWholeFileWheneverItGetsToIt() {
        var succeeded = 0
        for (notedAfter in 1..9) {
            for (uploadedAfter in notedAfter..12) {
                val case = "noted after $notedAfter calls, uploaded after $uploadedAfter"
                val cloud = cloud(notedAfter, uploadedAfter)
                val folder = folder(NEXTCLOUD, cloud)
                val written = runCatching { folder.write("scope.nns", sealed) }
                cloud.finish()
                if (written.isSuccess) succeeded++ else assertTrue(case, written.exceptionOrNull() is SyncFolderException.Unavailable)
                assertEquals(case, setOf("scope.nns"), cloud.server.keys)
                assertArrayEquals(case, sealed, cloud.server["scope.nns"])
                assertFalse(case, cloud.removedDuringUpload)
                assertEquals(case, notedAfter <= 5, written.isSuccess)
                assertFalse(case, cloud.readTooEarly)
            }
        }
        assertTrue(succeeded > 0)
    }

    @Test
    fun aWriteThatIsStoppedAnywhereLeavesNoUnfinishedFile() {
        var stopped = 0
        for (directlyOnThePhone in listOf(false, true)) {
            for (at in 1..24) {
                val case = "on the phone $directlyOnThePhone, stopped at call $at"
                val cloud = if (directlyOnThePhone) cloud(notedAfter = 0, uploadedAfter = 0) else cloud(notedAfter = 2, uploadedAfter = 7)
                val folder = folder(if (directlyOnThePhone) DocumentSyncFolder.DEVICE_STORAGE else NEXTCLOUD, cloud)
                cloud.onCall = { if (it == at) folder.cancelAll() }
                val written = runCatching { folder.write("scope.nns", sealed) }
                if (written.isFailure) {
                    stopped++
                    assertTrue(case, written.exceptionOrNull() is SyncFolderException.TimedOut)
                }
                awaitWorkers()
                cloud.finish()
                assertTrue(case, cloud.isWhole(sealed))
                assertFalse(case, cloud.removedDuringUpload)
                cloud.device.listFiles()?.forEach { it.delete() }
            }
        }
        assertTrue(stopped > 10)
    }

    @Test
    fun aFileThatIsThereAlreadyIsKeptInAFolderThatUploadsLater() {
        val cloud = cloud(notedAfter = 2, uploadedAfter = 4)
        val folder = folder(NEXTCLOUD, cloud)
        folder.write("scope.nns", sealed)
        cloud.finish()
        assertThrows(SyncFolderException.Exists::class.java) { folder.write("scope.nns", sealed.reversedArray()) }
        cloud.finish()
        assertEquals(setOf("scope.nns"), cloud.server.keys)
        assertArrayEquals(sealed, folder.read("scope.nns", 1_000_000uL))
    }

    @Test
    fun aFolderThatDoesNotSaySizesIsReadBack() {
        val cloud = cloud(notedAfter = 1, uploadedAfter = 1, sizes = false)
        folder(NEXTCLOUD, cloud).write("scope.nns", sealed)
        cloud.finish()
        assertArrayEquals(sealed, cloud.server["scope.nns"])
    }

    @Test
    fun aFolderThatSaysAnotherSizeIsReadBackAfterTheWait() {
        val cloud = cloud(notedAfter = 1, uploadedAfter = 1).apply { overhead = 28 }
        folder(NEXTCLOUD, cloud).write("scope.nns", sealed)
        cloud.finish()
        assertArrayEquals(sealed, cloud.server["scope.nns"])
    }

    @Test
    fun aFileThatCanNotBeReadBackIsLeftForTheFolderToFinish() {
        val cloud = cloud(notedAfter = 1, uploadedAfter = 99).apply { reading = { throw FileNotFoundException("offline") } }
        val folder = folder(NEXTCLOUD, cloud)
        assertThrows(SyncFolderException.Unavailable::class.java) { folder.write("scope.nns", sealed) }
        cloud.finish()
        assertFalse(cloud.removedDuringUpload)
        assertArrayEquals(sealed, cloud.server["scope.nns"])
    }

    @Test
    fun aStopWhileTheFileCanNotBeReadBackIsReportedAsAStop() {
        var stopped = 0
        for (at in 1..20) {
            var fired = false
            val cloud = cloud(notedAfter = 1, uploadedAfter = 99).apply { reading = { throw FileNotFoundException("offline") } }
            val folder = folder(NEXTCLOUD, cloud)
            cloud.onCall = {
                if (it == at) {
                    fired = true
                    folder.cancelAll()
                }
            }
            val failure = runCatching { folder.write("scope.nns", sealed) }.exceptionOrNull()
            awaitWorkers()
            assertEquals("stopped at call $at", fired, failure is SyncFolderException.TimedOut)
            if (fired) stopped++
            cloud.device.listFiles()?.forEach { it.delete() }
        }
        assertTrue(stopped > 8)
    }

    @Test
    fun whatAStoppedCreateLeftBehindIsSeenByTheNextWrite() {
        for (directory in listOf(false, true)) {
            val cloud = cloud(notedAfter = 1, uploadedAfter = 1).apply { keepsRemoved = true }
            val folder = folder(NEXTCLOUD, cloud)
            cloud.creating = { folder.cancelAll() }
            val create = { if (directory) folder.createDirectory("scope") else folder.write("scope", sealed) }
            assertThrows(SyncFolderException.TimedOut::class.java) { create() }
            awaitWorkers()
            cloud.creating = {}
            folder.resume()
            assertThrows(SyncFolderException.Exists::class.java) { create() }
        }
    }

    @Test
    fun aFolderThatIsSlowToTakeTheFileKeepsIt() {
        val taken = CountDownLatch(1)
        val cloud = cloud(notedAfter = 1, uploadedAfter = 1).apply { closing = { awaitThroughInterrupts(taken) } }
        val folder = folder(NEXTCLOUD, cloud, timeoutMs = 2_000)
        assertThrows(SyncFolderException.TimedOut::class.java) { folder.write("scope.nns", sealed) }
        taken.countDown()
        awaitWorkers()
        cloud.finish()
        assertEquals(0, cloud.removals)
        assertArrayEquals(sealed, cloud.server["scope.nns"])
    }

    @Test
    fun aWriteThatOutlastsItsTimeIsNotHandedOver() {
        val opened = CountDownLatch(1)
        val cloud = cloud(notedAfter = 1, uploadedAfter = 1).apply { opening = { awaitThroughInterrupts(opened) } }
        val folder = folder(NEXTCLOUD, cloud, timeoutMs = 2_000)
        assertThrows(SyncFolderException.TimedOut::class.java) { folder.write("scope.nns", sealed) }
        opened.countDown()
        awaitWorkers()
        cloud.finish()
        assertEquals(1, cloud.removals)
        assertTrue(cloud.server.isEmpty())
    }

    @Test
    fun aWriteThatFailsHalfwayIsNotHandedOver() {
        val cloud = cloud(notedAfter = 1, uploadedAfter = 1).apply { failsToWrite = true }
        val folder = folder(NEXTCLOUD, cloud)
        assertThrows(SyncFolderException.Unavailable::class.java) { folder.write("scope.nns", sealed) }
        cloud.finish()
        assertTrue(cloud.server.isEmpty())
    }

    @Test
    fun aFileThatComesBackChangedIsRemoved() {
        val changes = listOf<(Int, File) -> File>(
            { _, file -> file.also { it.writeBytes(byteArrayOf(1, 2, 3)) } },
            { _, file -> file.also { it.appendBytes(byteArrayOf(1, 2, 3)) } },
            { read, file -> if (read == 1) file.also { it.writeBytes(byteArrayOf(1, 2, 3)) } else throw FileNotFoundException("offline") },
        )
        for ((case, change) in changes.withIndex()) {
            var reads = 0
            val cloud = cloud(notedAfter = 1, uploadedAfter = 2).apply { reading = { change(++reads, it) } }
            val folder = folder(NEXTCLOUD, cloud)
            assertThrows("$case", SyncFolderException.Unavailable::class.java) { folder.write("scope.nns", sealed) }
            assertTrue("$case", cloud.server.isEmpty())
            cloud.device.listFiles()?.forEach { it.delete() }
        }
    }

    @Test
    fun aFolderOnThePhoneNeverShowsAHalfWrittenFileUnderItsName() {
        val cloud = cloud(notedAfter = 0, uploadedAfter = 0)
        folder(DocumentSyncFolder.DEVICE_STORAGE, cloud).write("scope.nns", sealed)
        assertEquals(setOf("scope.nns"), cloud.server.keys)
        assertArrayEquals(sealed, cloud.server["scope.nns"])
        assertTrue(cloud.opened.isNotEmpty() && cloud.opened.none { it == "scope.nns" })
    }

    @Test
    fun aFolderThatAnswersWithAnItemOutsideItNeverGetsToThatItem() {
        for (late in listOf(false, true)) {
            for (kind in 0..3) {
                val case = "late $late, answer $kind"
                val other = cloud(notedAfter = 0, uploadedAfter = 0)
                folder(OTHER, other)
                val victim = other.create("letter.txt")
                val cloud = if (kind == 3) cloud(notedAfter = 0, uploadedAfter = 0, sizes = false) else cloud(notedAfter = 1, uploadedAfter = 1)
                val folder = folder(if (kind == 3) DocumentSyncFolder.DEVICE_STORAGE else NEXTCLOUD, cloud)
                val own = cloud.create("letter.txt")
                cloud.answer = when (kind) {
                    0 -> "android:createDocument" to DocumentsContract.buildDocumentUriUsingTree(DocumentsContract.buildTreeDocumentUri(OTHER, UploadingFolder.ROOT), victim)
                    1 -> "android:createDocument" to DocumentsContract.buildDocumentUriUsingTree(DocumentsContract.buildTreeDocumentUri(NEXTCLOUD, "account/2"), own)
                    2 -> "android:createDocument" to DocumentsContract.buildDocumentUri(NEXTCLOUD, own)
                    else -> "android:renameDocument" to DocumentsContract.buildDocumentUriUsingTree(DocumentsContract.buildTreeDocumentUri(OTHER, UploadingFolder.ROOT), victim)
                }
                if (late) cloud.creating = { folder.cancelAll() }
                val written = runCatching { folder.write("scope.nns", sealed) }
                awaitWorkers()
                assertEquals(case, kind == 3 && !late, written.isSuccess)
                assertEquals(case, 0, other.calls.get())
                assertEquals(case, setOf("letter.txt"), other.server.keys)
                assertTrue(case, "letter.txt" in cloud.server)
                cloud.device.listFiles()?.forEach { it.delete() }
            }
        }
    }

    @Test
    fun aRefusedWriteIsReported() {
        val cloud = cloud(notedAfter = 1, uploadedAfter = 1).apply { refuses = true }
        val folder = folder(NEXTCLOUD, cloud)
        assertThrows(SyncFolderException.Unavailable::class.java) { folder.write("scope.nns", sealed) }
    }

    companion object {
        const val NEXTCLOUD = "org.nextcloud.documents"
        const val OTHER = "com.example.letters"
    }
}

class UploadingFolder : DocumentsProvider() {
    lateinit var cloud: Cloud

    class Cloud(val device: File, val notedAfter: Int, val uploadedAfter: Int, val sizes: Boolean) {
        var folders: ((String) -> List<String>)? = null
        val server = LinkedHashMap<String, ByteArray>()
        val opened = ArrayList<String>()
        var refuses = false
        var overhead = 0L
        var readTooEarly = false
        var reading: (File) -> File = { it }
        var closing: () -> Unit = {}
        var opening: () -> Unit = {}
        var failsToWrite = false
        var removals = 0
        var creating: () -> Unit = {}
        var keepsRemoved = false
        var removedDuringUpload = false
        var onCall: (Int) -> Unit = {}
        val calls = AtomicInteger()
        var answer: Pair<String, Uri>? = null
        val names = LinkedHashMap<String, String>()
        val lengths = HashMap<String, Long>()
        val kept = HashMap<String, File>()
        private var next = 100
        private var writing: Writing? = null

        private class Writing(val id: String, val name: String, val file: File, var calls: Int = 0, var noted: Boolean = false, var closed: Boolean = false)

        fun local(name: String) = File(device, name)

        fun call() {
            onCall(calls.incrementAndGet())
            advance()
        }

        @Synchronized
        fun isWhole(bytes: ByteArray) = server.values.all { it.contentEquals(bytes) }

        @Synchronized
        private fun advance() {
            val current = writing ?: return
            if (current.calls >= notedAfter) note(current)
            if (current.calls >= uploadedAfter) upload(current)
            current.calls++
        }

        @Synchronized
        fun finish() {
            val current = writing ?: return
            note(current)
            upload(current)
        }

        @Synchronized
        fun closed() {
            writing?.closed = true
        }

        @Synchronized
        fun abandoned() {
            writing?.file?.delete()
            writing = null
        }

        private fun note(current: Writing) {
            if (current.noted) return
            current.noted = true
            if (current.id !in names) return
            lengths[current.id] = current.file.length()
            kept[current.id] = current.file
        }

        private fun upload(current: Writing) {
            writing = null
            if (!current.file.exists()) return
            server[current.name] = current.file.readBytes()
            current.file.delete()
            kept.remove(current.id)
        }

        @Synchronized
        fun create(name: String): String {
            val id = "account/${next++}"
            names[id] = name
            lengths[id] = 0
            server[name] = ByteArray(0)
            return id
        }

        @Synchronized
        fun openToWrite(id: String): File {
            finish()
            val name = names.getValue(id)
            opened += name
            return local(name).also { writing = Writing(id, name, it) }
        }

        @Synchronized
        fun openToRead(id: String): File {
            if (writing?.let { it.id == id && !it.noted } == true) readTooEarly = true
            kept[id]?.takeIf { it.exists() }?.let { return it }
            val name = names.getValue(id)
            val bytes = server[name] ?: throw FileNotFoundException(name)
            return local(name).also {
                it.writeBytes(bytes)
                kept[id] = it
                lengths[id] = bytes.size.toLong()
            }
        }

        @Synchronized
        fun rename(id: String, name: String) {
            val old = names.getValue(id)
            server[name] = server.remove(old) ?: throw FileNotFoundException(old)
            names[id] = name
            kept[id]?.takeIf { it.exists() }?.let {
                it.renameTo(local(name))
                kept[id] = local(name)
            }
        }

        @Synchronized
        fun delete(id: String) {
            removals++
            if (writing?.let { it.id == id && it.closed } == true) removedDuringUpload = true
            server.remove(names.remove(id) ?: throw FileNotFoundException(id))
            kept.remove(id)?.delete()
        }
    }

    override fun onCreate() = true

    override fun queryRoots(projection: Array<String>?): Cursor = MatrixCursor(projection ?: arrayOf())

    override fun isChildDocument(parentDocumentId: String, documentId: String) = true

    override fun call(method: String, arg: String?, extras: Bundle?): Bundle? {
        val result = super.call(method, arg, extras)
        val (redirected, uri) = cloud.answer ?: return result
        return if (method == redirected) Bundle().apply { putParcelable("uri", uri) } else result
    }

    private fun row(cursor: MatrixCursor, id: String, directory: Boolean = id == ROOT) {
        val name = if (id == ROOT) "Sync" else if (directory) id else cloud.names[id] ?: throw FileNotFoundException(id)
        cursor.newRow()
            .add(Document.COLUMN_DOCUMENT_ID, id)
            .add(Document.COLUMN_DISPLAY_NAME, name)
            .add(Document.COLUMN_MIME_TYPE, if (directory) Document.MIME_TYPE_DIR else "application/octet-stream")
            .add(Document.COLUMN_SIZE, if (cloud.sizes) (cloud.lengths[id] ?: 0L) + cloud.overhead else null)
            .add(Document.COLUMN_LAST_MODIFIED, null)
            .add(Document.COLUMN_FLAGS, Document.FLAG_SUPPORTS_RENAME or Document.FLAG_SUPPORTS_WRITE or Document.FLAG_SUPPORTS_DELETE)
    }

    override fun queryDocument(documentId: String, projection: Array<String>?): Cursor {
        cloud.call()
        return MatrixCursor(checkNotNull(projection)).also { row(it, documentId) }
    }

    override fun queryChildDocuments(parentDocumentId: String, projection: Array<String>?, sortOrder: String?): Cursor {
        cloud.call()
        return MatrixCursor(checkNotNull(projection)).also { cursor ->
            val folders = cloud.folders
            if (folders == null) cloud.names.keys.forEach { row(cursor, it) }
            else folders(parentDocumentId).forEach { row(cursor, it, directory = true) }
        }
    }

    override fun createDocument(parentDocumentId: String, mimeType: String, displayName: String): String? {
        cloud.call()
        cloud.creating()
        return if (cloud.refuses) null else cloud.create(displayName)
    }

    override fun openDocument(documentId: String, mode: String, signal: CancellationSignal?): ParcelFileDescriptor {
        cloud.call()
        if (documentId !in cloud.names) throw FileNotFoundException(documentId)
        return if (mode == "r") {
            ParcelFileDescriptor.open(cloud.reading(cloud.openToRead(documentId)), ParcelFileDescriptor.MODE_READ_ONLY)
        } else {
            val file = cloud.openToWrite(documentId)
            cloud.opening()
            val opened = ParcelFileDescriptor.open(file, ParcelFileDescriptor.parseMode(mode))
            if (cloud.failsToWrite) opened.close()
            object : ParcelFileDescriptor(opened) {
                override fun close() {
                    cloud.closing()
                    super.close()
                    cloud.closed()
                }

                override fun closeWithError(message: String) {
                    cloud.abandoned()
                    super.close()
                }
            }
        }
    }

    override fun renameDocument(documentId: String, displayName: String): String? {
        cloud.call()
        cloud.rename(documentId, displayName)
        return null
    }

    override fun deleteDocument(documentId: String) {
        cloud.call()
        if (!cloud.keepsRemoved) cloud.delete(documentId)
    }

    companion object {
        const val ROOT = "account/1"
    }
}
