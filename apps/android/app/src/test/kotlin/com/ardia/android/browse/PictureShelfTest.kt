package com.ardia.android.browse

import android.content.ComponentCallbacks2
import com.ardia.mobile.ArchiveCursor
import com.ardia.mobile.Tab
import com.ardia.mobile.TabOrigin
import com.ardia.mobile.TabSpaces
import com.ardia.mobile.TabsSnapshot
import java.io.File
import java.io.IOException
import java.nio.file.Files
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PictureShelfTest {
    private val folder = Files.createTempDirectory("shelf").toFile()
    private val either = listOf(false, true)

    @After
    fun remove() {
        folder.deleteRecursively()
    }

    private fun files() = folder.list().orEmpty().toSet()

    private fun PictureShelf.keep(id: String, isPrivate: Boolean, picture: String = "picture of $id", isNewest: () -> Boolean = { true }) =
        keep(id, isPrivate, clears(), isNewest) { out -> out.write(picture.toByteArray()); true }

    private fun PictureShelf.read(id: String, file: String? = null) = reader(id, file)?.invoke()?.decodeToString()

    private fun tab(id: String, picture: String? = null, archivedAt: Long? = null) = Tab(
        id = id, url = "https://example.com/$id", title = id, faviconUrl = null, themeColor = null, snapshotFile = picture,
        isPrivate = false, pinnedKey = null, position = 0.0, createdMs = 0L, lastActiveMs = 0L, origin = TabOrigin.TYPED,
        archivedAtMs = archivedAt, spaceId = null, receivedKey = null, receivedFromDevice = null,
    )

    private fun tabs(open: List<Tab>, revision: ULong = 1uL) = TabsSnapshot(
        revision = revision, open = open, privates = emptyList(), selectedId = null, archivedCount = 0uL, canReopen = false,
        spaces = TabSpaces(current = null, defaultId = null, known = emptyList()),
    )

    @Test
    fun anIncognitoPictureNeverReachesTheDisk() {
        for (newest in either) for (encodes in either) for (throws in either) {
            val shelf = PictureShelf(folder)
            val kept = shelf.keep("secret", isPrivate = true, started = shelf.clears(), isNewest = { newest }) { out ->
                out.write(ByteArray(1024))
                assertEquals(emptySet<String>(), files())
                if (throws) throw IOException("no more room")
                encodes
            }
            val works = newest && encodes && !throws
            assertEquals(if (works) "secret.webp" else null, kept)
            assertEquals(works, shelf.reader("secret", null) != null)
            assertEquals(emptySet<String>(), files())
        }
    }

    @Test
    fun anIncognitoPictureStaysReadableUntilItsTabIsForgottenOrEverythingIsCleared() {
        val shelf = PictureShelf(folder)
        for (id in listOf("a", "b")) shelf.keep(id, isPrivate = true)
        assertEquals("picture of a", shelf.read("a"))
        shelf.forgetHeld("a")
        assertNull(shelf.read("a"))
        assertEquals("picture of b", shelf.read("b"))
        assertTrue(shelf.clear())
        assertNull(shelf.read("b"))
    }

    @Test
    @Suppress("DEPRECATION")
    fun incognitoPicturesOutliveTheBackgroundButNotAShortageOfMemory() {
        val levels = mapOf(
            ComponentCallbacks2.TRIM_MEMORY_RUNNING_MODERATE to false,
            ComponentCallbacks2.TRIM_MEMORY_RUNNING_LOW to false,
            ComponentCallbacks2.TRIM_MEMORY_RUNNING_CRITICAL to true,
            ComponentCallbacks2.TRIM_MEMORY_UI_HIDDEN to false,
            ComponentCallbacks2.TRIM_MEMORY_BACKGROUND to false,
            ComponentCallbacks2.TRIM_MEMORY_MODERATE to false,
            ComponentCallbacks2.TRIM_MEMORY_COMPLETE to true,
        )
        assertEquals(levels, levels.mapValues { (level, _) -> TabPictures.isShortOfMemory(level) })
        val trim = File("src/main/kotlin/com/ardia/android/ArdiaRustApp.kt").readText().substringAfter("private fun trimMemory(").substringBefore("\n    }")
        assertTrue("pictures.trimPrivate(level)" in trim)
    }

    @Test
    fun aPictureStillBeingMadeWhenMemoryRunsShortIsNotKept() {
        for (startedBefore in either) for (duringEncoding in either) {
            val shelf = PictureShelf(folder)
            val before = shelf.clears()
            if (!duringEncoding) shelf.forgetAllHeld()
            val started = if (startedBefore) before else shelf.clears()
            val kept = shelf.keep("secret", isPrivate = true, started = started, isNewest = { true }) { out ->
                out.write(1)
                if (duringEncoding) shelf.forgetAllHeld()
                true
            }
            val survives = !startedBefore && !duringEncoding
            assertEquals(survives, kept != null)
            assertEquals(survives, shelf.reader("secret", null) != null)
        }
    }

    @Test
    fun theOldestIncognitoPicturesLeaveOnceTheyTakeTooMuchMemory() {
        val shelf = PictureShelf(folder, privateLimit = 10)
        shelf.keep("a", isPrivate = true, picture = "1234")
        shelf.keep("b", isPrivate = true, picture = "1234")
        shelf.read("a")
        shelf.keep("c", isPrivate = true, picture = "1234")
        assertEquals(listOf("1234", null, "1234"), listOf("a", "b", "c").map { shelf.read(it) })
        shelf.keep("huge", isPrivate = true, picture = "12345678901")
        assertEquals(listOf(null, null, null), listOf("a", "c", "huge").map { shelf.read(it) })
    }

    @Test
    fun aNormalPictureIsAFileAndAnOutdatedOneLeavesNothing() {
        val shelf = PictureShelf(folder)
        assertEquals("tab.webp", shelf.keep("tab", isPrivate = false))
        assertArrayEquals("picture of tab".toByteArray(), folder.resolve("tab.webp").readBytes())
        assertEquals("picture of tab", shelf.read("tab", "tab.webp"))
        assertNull(shelf.read("tab"))
        assertNull(shelf.keep("late", isPrivate = false, isNewest = { false }))
        assertNull(shelf.keep("broken", isPrivate = false, started = shelf.clears(), isNewest = { true }) { false })
        assertEquals(setOf("tab.webp"), files())
        assertTrue(shelf.deleteFile("tab"))
        assertEquals(emptySet<String>(), files())
    }

    @Test
    fun aStartDeletesThePicturesNoTabOwnsAndKeepsTheOthers() = runBlocking {
        val archive = (0 until 250).map { tab("archived-$it", archivedAt = 1_000L - it) }
        val open = listOf(tab("open"), tab("carried", picture = "older-name.webp"))
        val owned = setOf("open.webp", "open.webp.partial", "older-name.webp", "archived-0.webp", "archived-100.webp", "archived-249.webp")
        val left = setOf("incognito.webp", "incognito.webp.partial", ".half.webp.expo", "closed.webp")
        for (name in owned + left) folder.resolve(name).writeText("shot")
        val asked = mutableListOf<ArchiveCursor?>()
        val deleted = PictureShelf(folder).deleteUnowned {
            PictureShelf.namesOf({ tabs(open) }) { cursor, size ->
                asked += cursor
                val from = if (cursor == null) 0 else archive.indexOfFirst { it.id == cursor.id } + 1
                archive.drop(from).take(size.toInt())
            }
        }
        assertEquals(left.size, deleted)
        assertEquals(owned, files())
        assertEquals(listOf(null, "archived-99", "archived-199"), asked.map { it?.id })
    }

    @Test
    fun aTabRestoredAndArchivedAgainWhileTheTabsAreReadKeepsItsPicture() = runBlocking {
        for (changes in listOf(1, 4, 5)) {
            for (name in listOf("moved.webp", "left.webp")) folder.resolve(name).writeText("shot")
            var revision = 1uL
            var reads = 0
            val deleted = PictureShelf(folder).deleteUnowned {
                PictureShelf.namesOf({ tabs(emptyList(), revision) }) { _, _ ->
                    reads += 1
                    if (reads > changes) return@namesOf listOf(tab("moved", archivedAt = 1L))
                    revision += 2uL
                    emptyList()
                }
            }
            val settles = changes < 5
            assertEquals(if (settles) 1 else 0, deleted)
            assertEquals(if (settles) setOf("moved.webp") else setOf("moved.webp", "left.webp"), files())
            assertEquals(minOf(changes + 1, 5), reads)
        }
    }

    @Test
    fun nothingIsDeletedWhenTheTabsCannotBeRead() = runBlocking {
        folder.resolve("tab.webp").writeText("shot")
        val shelf = PictureShelf(folder)
        assertTrue(runCatching { shelf.deleteUnowned { throw IOException("the database is busy") } }.isFailure)
        assertEquals(setOf("tab.webp"), files())
    }

    @Test
    fun everyPictureGoesThroughTheShelfAndEveryStartCleansUp() {
        val root = File("src/main/kotlin/com/ardia/android")
        val pictures = root.resolve("browse/TabPictures.kt").readText()
        assertFalse(Regex("""outputStream|writeBytes|renameTo|BitmapFactory\.decodeFile""").containsMatchIn(pictures))
        val browser = root.resolve("browse/Browser.kt").readText()
        val saves = Regex("""pictures\.save\(.*\)""").findAll(browser).map { it.value }.toList()
        assertEquals(1, saves.size)
        assertTrue(saves.single().contains("page.isPrivate)"))
        assertTrue("pictures.forgetPrivate()" in browser.substringAfter("private fun clearPrivateSession() {").substringBefore("\n    }\n"))
        val settle = root.resolve("ArdiaRustApp.kt").readText().substringAfter("private suspend fun settle(").substringBefore("\n    }\n")
        assertTrue(settle.indexOf("store.maintain()") in 0 until settle.indexOf("browser.pictures.deleteUnowned(store.tabs)"))
    }

    @Test
    fun aPictureIsCountedBeforeItIsTakenAndAClosedTabGetsNone() {
        val browser = File("src/main/kotlin/com/ardia/android/browse/Browser.kt").readText()
        val capture = browser.substringAfter("private fun capture(page: Page): Job {").substringBefore("\n    }\n")
        val steps = listOf("val clears = pictures.clears()", "pictureOf(page)", "if (tab(id) == null) return@launch", "pictures.save(id, picture, started, clears, page.isPrivate)").map(capture::indexOf)
        assertTrue(steps.all { it >= 0 })
        assertEquals(steps.sorted(), steps)
        assertTrue("pictures.willShow(page.id, page.isPrivate)" in browser)
    }
}
