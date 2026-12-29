package com.ardia.logins

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class LoginFieldsTest {
    private val token = "0123456789abcdef0123456789abcdef"
    private val field = "fedcba9876543210fedcba9876543210"
    private val shop = LoginEntry("a".repeat(22), "p1", LoginOrigin.parse("https://shop.example")!!, "ada", "Personal", "a".repeat(22))
    private val shopPort = LoginEntry("b".repeat(22), "p1", LoginOrigin.parse("https://shop.example:8443")!!, "ada", "Personal", "a".repeat(22))
    private val other = LoginEntry("c".repeat(22), "p1", LoginOrigin.parse("https://other.example")!!, "ada", "Personal", "a".repeat(22))
    private val index = listOf(shop, shopPort, other)

    @Test
    fun aFieldReportIsOnlyItsTokenAndKind() {
        assertEquals(LoginFieldReport(token, field, true, false), LoginFields.parse("loginField:{\"t\":\"$token\",\"f\":\"$field\",\"p\":true}"))
        assertEquals(LoginFieldReport(token, field, false, false), LoginFields.parse("loginField:{\"t\":\"$token\",\"f\":\"$field\",\"p\":false}"))
        assertEquals(LoginFieldReport(token, field, false, true), LoginFields.parse("loginField:{\"t\":\"$token\",\"f\":\"$field\",\"p\":false,\"u\":true}"))
        for (bad in listOf(
            "loginField:{\"t\":\"$token\",\"f\":\"$field\",\"p\":true,\"u\":true}",
            "loginField:{\"t\":\"$token\",\"f\":\"$field\",\"p\":false,\"u\":false}",
            "loginField:{\"t\":\"$token\",\"f\":\"$field\",\"p\":true,\"origin\":\"https://shop.example\"}",
            "loginField:{\"t\":\"${token.uppercase()}\",\"f\":\"$field\",\"p\":true}",
            "loginField:{\"t\":\"$token\",\"p\":true}",
            "loginField:{\"f\":\"$field\",\"t\":\"$token\",\"p\":true}",
            "loginField:hide",
            "loginField:",
            null,
        )) {
            assertNull(bad, LoginFields.parse(bad))
        }
    }

    @Test
    fun hostileReportsAreDropped() {
        for ((id, value) in SharedFixtures.hostile) {
            for (candidate in listOf(value, "loginField:$value", "loginField:{\"t\":\"$value\",\"f\":\"$field\",\"p\":true}", "loginField:{\"t\":\"$token\",\"f\":\"$value\",\"p\":true}", "loginField:{\"t\":\"$token\",\"f\":\"$field\",\"p\":$value}", "loginField:{\"t\":\"$token$value\",\"f\":\"$field\",\"p\":true}")) {
                val report = LoginFields.parse(candidate) ?: continue
                assertEquals(id, token.length, report.token.length)
                assertTrue(id, report.token.all { it in "0123456789abcdef" })
            }
        }
    }

    @Test
    fun theOriginIsTheTabsCommittedOneAndTheFrameMustShareIt() {
        assertEquals(PageOrigin("shop.example", null), LoginFields.pageOrigin("https://shop.example/login", "https://shop.example"))
        assertEquals(PageOrigin("shop.example", 8443), LoginFields.pageOrigin("https://shop.example:8443/login", "https://shop.example:8443"))
        assertNull(LoginFields.pageOrigin("https://shop.example/login", "https://ads.example"))
        assertNull(LoginFields.pageOrigin("https://shop.example/login", "https://shop.example:8443"))
        assertNull(LoginFields.pageOrigin("https://shop.example:8443/login", "https://shop.example"))
        assertNull(LoginFields.pageOrigin("http://shop.example/login", "http://shop.example"))
        assertNull(LoginFields.pageOrigin(null, "https://shop.example"))
        assertNull(LoginFields.pageOrigin("https://shop.example/", "null"))
    }

    @Test
    fun onlyTheExactOriginsLoginsAreOffered() {
        assertEquals(listOf(shop), LoginFields.offered(PageOrigin("shop.example", null), index))
        assertEquals(listOf(shopPort), LoginFields.offered(PageOrigin("shop.example", 8443), index))
        assertEquals(emptyList<LoginEntry>(), LoginFields.offered(PageOrigin("login.shop.example", null), index))
        assertEquals(emptyList<LoginEntry>(), LoginFields.offered(PageOrigin("example", null), index))
    }

    @Test
    fun hostileOriginsNeverReachALogin() {
        for ((id, value) in SharedFixtures.hostile) {
            for ((committed, frame) in listOf(value to value, "https://shop.example/" to value, value to "https://shop.example", "https://shop.example/" to "https://shop.example$value", "https://shop.example$value/" to "https://shop.example$value")) {
                val page = LoginFields.pageOrigin(committed, frame) ?: continue
                val offered = LoginFields.offered(page, index)
                assertTrue(id, offered.isEmpty() || offered.all { page.admits(it.origin) && it.origin.host == page.host })
                assertTrue(id, LoginOrigin.isHost(page.host))
            }
        }
    }

    @Test
    fun theFillMessageCarriesTheValuesSafely() {
        val password = "p\"a\\s\ns w\u0000rd".toCharArray()
        val message = LoginFields.fill(token, field, "ada</script>\u2028\ud800", password)
        assertTrue(message.startsWith(LoginFields.FILL))
        val parsed = JSONObject(message.removePrefix(LoginFields.FILL))
        assertEquals(token, parsed.getString("t"))
        assertEquals(field, parsed.getString("f"))
        assertEquals("ada</script>\u2028\ud800", parsed.getString("u"))
        assertTrue(message.all { it.code in 0x20..0x7e || it.code > 0x9f && !Character.isSurrogate(it) && it.code !in 0x2028..0x2029 })
        assertEquals(String(password), parsed.getString("p"))
        assertTrue(message.none { it == '\n' || it == ' ' || it == '\u0000' })
    }

    @Test
    fun theUsernameOnlyFillMessageCarriesOnlyTheUsernameSafely() {
        val message = LoginFields.fillUsername(token, field, "ada\"\\</script>\n\u2028\u0000")
        assertTrue(message.startsWith(LoginFields.FILL_USERNAME))
        val parsed = JSONObject(message.removePrefix(LoginFields.FILL_USERNAME))
        assertEquals(token, parsed.getString("t"))
        assertEquals(field, parsed.getString("f"))
        assertEquals("ada\"\\</script>\n\u2028\u0000", parsed.getString("u"))
        assertEquals(3, parsed.length())
        assertTrue(message.all { it.code in 0x20..0x7e || it.code > 0x9f && !Character.isSurrogate(it) && it.code !in 0x2028..0x2029 })
        assertTrue(message.none { it == '\n' || it == '\u2028' || it == '\u0000' })
    }

    @Test
    fun anAcknowledgementIsOnlyItsTokenAndOutcome() {
        assertEquals(LoginFillAck(token, field, true), LoginFields.ack("loginFilled:{\"t\":\"$token\",\"f\":\"$field\"}"))
        assertEquals(LoginFillAck(token, field, false), LoginFields.ack("loginFillRefused:{\"t\":\"$token\",\"f\":\"$field\"}"))
        assertNull(LoginFields.ack("loginFilled:{\"t\":\"$token\"}"))
        assertNull(LoginFields.ack("loginFilled:{\"t\":\"$token\",\"f\":\"$field\",\"p\":1}"))
        for ((id, value) in SharedFixtures.hostile) assertNull(id, LoginFields.ack("loginFilled:$value"))
    }
}
