package com.ardia.logins

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class LoginOriginTest {
    @Test
    fun theSinkAcceptsExactlyWhatTheCompanionViewDoes() {
        assertEquals(emptyList<String>(), SharedFixtures.fineOrigins.filter { LoginOrigin.parse(it)?.serialized != it })
        assertEquals(emptyList<String>(), SharedFixtures.refusedOrigins.filter { LoginOrigin.parse(it) != null })
    }

    @Test
    fun theDestinationUsesTheSameRuleAsStorage() {
        for (origin in SharedFixtures.fineOrigins) {
            val stored = LoginOrigin.parse(origin)!!
            for (url in listOf(origin, "$origin/", "$origin/login?next=/", "$origin#top")) {
                val page = PageOrigin.ofUrl(url)
                assertEquals(url, PageOrigin(stored.host, stored.port), page)
                assertTrue(url, page!!.admits(stored))
            }
        }
        for (origin in SharedFixtures.refusedOrigins) {
            val page = PageOrigin.ofUrl(origin) ?: continue
            assertNotEquals(origin, origin, page.serialized)
            assertFalse(origin, LoginOrigin.parse(origin) != null)
        }
    }

    @Test
    fun noHostileStringParsesUnlessItRoundTripsAsAnHttpsOrigin() {
        for ((id, value) in SharedFixtures.hostile) {
            for (candidate in listOf(value, "https://$value", "https://shop.example$value", "https://$value.example", "https://shop.example:$value", "$value://shop.example")) {
                val parsed = LoginOrigin.parse(candidate) ?: continue
                assertEquals(id, candidate, parsed.serialized)
                assertTrue(id, candidate.startsWith("https://"))
                assertTrue(id, parsed.host.all { it in 'a'..'z' || it in '0'..'9' || it in "._-" })
            }
        }
    }

    @Test
    fun hostileUsernamesAreShownWithoutAnythingThatHidesOrBreaksText() {
        val hidden = SharedFixtures.hostile.filter { (id, _) -> id.startsWith("lineBreak.") || id.startsWith("control.") || id.startsWith("smuggle.") }
        assertTrue(hidden.size > 20)
        for ((id, value) in hidden) {
            val shown = LoginOrigin.shown("ada$value")
            assertTrue(id, shown.startsWith("ada"))
            assertTrue(id, shown.none { it.code < 0x20 || it.code in 0x7f..0x9f || it.code in 0x200b..0x200f || it.code in 0x2028..0x202e || it.code in 0x2060..0x2069 || it.code == 0xfeff || it.code == 0xad })
        }
        assertTrue(LoginOrigin.shown("x\ud800y\udc00").none { Character.isSurrogate(it) })
        assertTrue(LoginOrigin.shown("😀") == "😀")
        assertTrue(LoginOrigin.shown("ada@shop.example") == "ada@shop.example")
        assertTrue(LoginOrigin.shown("") == "")
    }

    @Test
    fun anArdiaTabsCommittedUrlGivesItsExactOrigin() {
        assertEquals(PageOrigin("shop.example", 8443), PageOrigin.ofUrl("https://shop.example:8443/login?x=1"))
        assertNull(PageOrigin.ofUrl("https://shop.example:443/"))
        assertNull(PageOrigin.ofUrl("https://Shop.example/"))
        assertNull(PageOrigin.ofUrl("http://shop.example/"))
        assertNull(PageOrigin.ofUrl("https://user@shop.example/"))
        for ((id, value) in SharedFixtures.hostile) {
            val page = PageOrigin.ofUrl(value) ?: PageOrigin.ofUrl("https://$value/") ?: continue
            assertTrue(id, LoginOrigin.isHost(page.host))
        }
    }
}
