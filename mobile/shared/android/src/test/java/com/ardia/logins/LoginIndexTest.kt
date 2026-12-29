package com.ardia.logins

import com.ardia.sync.SyncedLogin
import java.io.File
import java.nio.file.Files
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LoginIndexTest {
    private val seal = "c2VhbGVk"

    @Test
    fun aSealIsBase64WithinTheCompanionsBound() {
        for (fine in listOf("c2VhbGVk", "AAAA", "AAA=", "AA==", "A".repeat(LoginRows.LONGEST_SEALED))) assertTrue(fine, LoginRows.isSeal(fine))
        for (bad in listOf("", "AAA", "A===", "AA=A", "c2Vh bGVk", "c2VhbGVk\n", "-_-_", "A".repeat(LoginRows.LONGEST_SEALED + 4), "ÄÄÄÄ")) assertFalse(bad, LoginRows.isSeal(bad))
    }

    @Test
    fun escapedBytesCountsExactlyLikeTheCompanion() {
        val samples = listOf("", "ada", "\"", "\\", "/", "https://shop.example", "\n", "\u0000", "\u001f", "\u2028", "\u2029", "é", "€", "😀", "\ud800", "\udc00", "a\ud83dz", "\ud83d\ude00\ud83d", "\u007f", "\u0080", "\u07ff", "\u0800", "\uffff") +
            SharedFixtures.hostile.map { it.second }
        for ((text, expected) in SharedFixtures.escapedBytes) assertEquals(expected, LoginRows.escapedBytes(text))
        assertEquals(samples.map(SharedFixtures::escapedSize), samples.map { LoginRows.escapedBytes(it) })
    }

    @Test
    fun aJsonEscapedUsernameIsBoundedLikeTheCompanion() {
        val row = { username: String -> LoginRows.eligible(listOf(owner("p1", SyncedLogin("https://shop.example", username, seal))), emptyList(), false).rows }
        assertEquals(1, row("\"".repeat(256)).size)
        assertEquals(0, row("\"".repeat(256) + "a").size)
        assertEquals(1, row("a".repeat(256)).size)
    }

    @Test
    fun theBudgetIsOneListAcrossOwnersInTheCompanionsOrder() {
        val big = "A".repeat(8_000)
        val many = (0 until 600).map { SyncedLogin("https://s$it.example", "u", big) }
        val eligible = LoginRows.eligible(listOf(owner("p2", *many.toTypedArray()), owner("p1", *many.toTypedArray())), emptyList(), false)
        assertTrue(eligible.truncated)
        assertTrue(eligible.rows.sumOf { LoginRows.charge(it).toLong() } <= LoginRows.MOST_LOGIN_BYTES)
        assertEquals("p1", eligible.rows.first().owner)
        val count = LoginRows.eligible(listOf(owner("p1", *(0 until LoginRows.MOST_LOGINS + 5).map { SyncedLogin("https://s$it.example", "u", seal) }.toTypedArray())), emptyList(), false)
        assertEquals(LoginRows.MOST_LOGINS, count.rows.size)
        assertTrue(count.truncated)
        assertTrue(LoginRows.eligible(emptyList(), emptyList(), true).truncated)
    }

    @Test
    fun aRowIsCheckedTheSameWayOnReadAsOnWrite() {
        val good = LoginRows.eligible(listOf(owner("p1", SyncedLogin("https://shop.example", "ada", seal))), emptyList(), false).rows.single()
        assertTrue(LoginRows.within(listOf(good)))
        assertFalse(LoginRows.within(listOf(good, good)))
        val withId = { row: IndexRow -> row.copy(id = LoginRows.recordId(row.owner, row.origin, row.username)) }
        for (bad in listOf(good.copy(id = "x".repeat(22)), good.copy(origin = "http://shop.example"), good.copy(sealed = "no!e"), good.copy(owner = "bad owner"), withId(good.copy(username = "é".repeat(257))))) {
            assertFalse(bad.toString(), LoginRows.within(listOf(bad)))
        }
        for (fine in listOf(withId(good.copy(username = "ada\u202e")), withId(good.copy(owner = "bad owner\n")), withId(good.copy(username = "\ud800" + "é".repeat(253))))) {
            assertTrue(fine.toString(), LoginRows.within(listOf(fine)))
        }
    }

    @Test
    fun aMixedListIsEligibleExactlyAsTheCompanionEmitsIt() {
        val seals = listOf("c2VhbGVk", "A".repeat(LoginRows.LONGEST_SEALED), "AAA=", "no!e", "c2Vh bGVk", "A".repeat(LoginRows.LONGEST_SEALED + 4))
        val usernames = listOf("ada", "", "\"".repeat(256), "\"".repeat(256) + "a", "a".repeat(512), "é".repeat(256), "é".repeat(257), "ada\u202e", "\u200bzero", "x\ud800", "\udc00", "ada\ud800", "ada\ud801", "😀".repeat(128), "😀".repeat(129), "tab\there", "nul\u0000") +
            SharedFixtures.hostile.map { it.second }.take(40)
        val origins = listOf("https://shop.example", "https://bank.example:8443", "https://shop.example:443", "http://shop.example", "https://SHOP.example", "https://1.2.3.4", "https://1.2.3.256") + SharedFixtures.refusedOrigins.take(10)
        val owners = listOf("p1", "bad owner\n", "Ω", "p1")
        val logins = owners.distinct().associateWith { owner ->
            origins.flatMapIndexed { i, origin -> usernames.mapIndexed { j, username -> Triple(origin, username, seals[(i + j + owner.length) % seals.size]) } }
        }
        val accepted = setOf("https://shop.example", "https://bank.example:8443", "https://1.2.3.4")
        val view = owners.distinct().sorted().map { id ->
            val rows = logins.getValue(id).associateBy { it.first to it.second }.values
                .filter { (origin, username, sealed) ->
                    origin in accepted && SharedFixtures.escapedSize(username) <= 512 && sealed in seals.take(3)
                }
                .map { (origin, username, sealed) -> SyncedLogin(origin, username, sealed) }
                .sortedWith(compareBy({ it.origin }, { it.username }))
            owner(id, *rows.toTypedArray())
        }
        val emitted = view.flatMap { owner -> owner.logins.map { listOf(owner.owner, it.origin, it.username, it.sealed) } }
        assertTrue(emitted.size > 50)
        val kept = LoginRows.eligible(view, emptyList(), false)
        assertEquals(emitted, kept.rows.map { listOf(it.owner, it.origin, it.username, it.sealed) })
        assertFalse(kept.truncated)
    }

    @Test
    fun usernamesThatDifferOnlyByALoneSurrogateStayTwoRows() {
        assertTrue(LoginRows.recordId("p1", "https://shop.example", "ada\ud800") != LoginRows.recordId("p1", "https://shop.example", "ada\ud801"))
        val rows = LoginRows.eligible(listOf(owner("p1", SyncedLogin("https://shop.example", "ada\ud800", seal), SyncedLogin("https://shop.example", "ada\ud801", seal))), emptyList(), false).rows
        assertEquals(2, rows.size)
    }

    @Test
    fun anOwnerLongerThanTheBoundIsNotIndexedSoTheIndexAlwaysFitsItsCap() {
        val login = SyncedLogin("https://shop.example", "ada", seal)
        val rows = LoginRows.eligible(listOf(owner("o".repeat(LoginRows.LONGEST_OWNER_ESCAPED_BYTES), login), owner("o".repeat(LoginRows.LONGEST_OWNER_ESCAPED_BYTES + 1), login), owner("\"".repeat(LoginRows.LONGEST_OWNER_ESCAPED_BYTES / 2 + 1), login)), emptyList(), false).rows
        assertEquals(listOf("o".repeat(LoginRows.LONGEST_OWNER_ESCAPED_BYTES)), rows.map { it.owner })
    }

    @Test
    fun theWriterRefusesAnIndexOverItsCapAndLeavesNoFile() {
        val directory: File = Files.createTempDirectory("index").toFile()
        val huge = IndexRow(LoginRows.recordId("p1", "https://shop.example", "ada"), "p1", null, "https://shop.example", "ada", "A".repeat(LoginRows.MOST_INDEX_BYTES.toInt() + 8))
        assertFalse(LoginFiles(directory).writeIndex(IndexFile(activation = "a".repeat(22), connection = "s1", rows = listOf(huge))))
        assertFalse(File(directory, LoginFiles.INDEX).exists())
        directory.deleteRecursively()
    }

    @Test
    fun aStateTheReaderCantSeeIsUnreadableNotAbsent() {
        val directory: File = Files.createTempDirectory("index").toFile()
        val files = LoginFiles(directory)
        assertTrue(files.writeState(StateFile(activation = "a".repeat(22), connection = "s1", serial = 1, digest = "d")))
        assertTrue(directory.setExecutable(false, false) && directory.setReadable(false, false))
        try {
            org.junit.Assume.assumeFalse("running as a user who can read anything", File(directory, LoginFiles.STATE).canRead())
            assertEquals(Read.Unreadable, files.readState())
        } finally {
            directory.setExecutable(true, false)
            directory.setReadable(true, false)
            directory.deleteRecursively()
        }
    }

    @Test(timeout = 30_000)
    fun aNodeHelperThatNeverEndsFailsWithinItsDeadline() {
        val failure = runCatching { SharedFixtures.runNode(listOf("-e", "setInterval(() => {}, 1000)"), seconds = 2) }.exceptionOrNull()
        assertTrue(failure.toString(), failure?.message?.contains("didn't finish") == true)
    }

    @Test
    fun filesAreBoundedAndStrict() {
        val directory: File = Files.createTempDirectory("index").toFile()
        val files = LoginFiles(directory)
        assertEquals(Read.Absent, files.readState())
        File(directory, LoginFiles.STATE).writeText("{")
        assertEquals(Read.Malformed, files.readState())
        File(directory, LoginFiles.STATE).writeText("""{"format":1,"activation":"a","connection":"s1","serial":1,"digest":"d","extra":true}""")
        assertEquals(Read.Malformed, files.readState())
        File(directory, LoginFiles.STATE).writeText("x".repeat((LoginFiles.MOST_SMALL_BYTES + 1).toInt()))
        assertEquals(Read.Malformed, files.readState())
        assertTrue(files.writeState(StateFile(activation = "a".repeat(22), connection = "s1", serial = 3, digest = "d")))
        assertEquals(Read.Present(StateFile(activation = "a".repeat(22), connection = "s1", serial = 3, digest = "d")), files.readState())
        assertTrue(files.deleteAll())
        assertEquals(emptyList<String>(), directory.list()!!.toList())
    }

    @Test
    fun theDigestChangesWithAnyFieldOfAnyRow() {
        val rows = LoginRows.eligible(listOf(owner("p1", SyncedLogin("https://shop.example", "ada", seal))), listOf(profile("p1", "Personal")), false).rows
        val digest = LoginRows.digest(rows)
        for (changed in listOf(rows[0].copy(sealed = "c2VhbGVl"), rows[0].copy(profile = "Work"), rows[0].copy(profile = null))) assertFalse(digest == LoginRows.digest(listOf(changed)))
        assertEquals(digest, LoginRows.digest(rows.toList()))
    }
}
