package com.ardia.browser

import java.net.URI
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PageMediaControlBoundaryTest {
    @Test
    fun sharedHostileInputsThroughIntakeCannotCreatePassiveOffersOrUnissuedCompletions() {
        val receipt = """{"state":"paused","playback":1,"systemPause":1,"title":"Track","position":4,"duration":120}"""
        val values = SharedHostileInputs.jsonValues() + SharedHostileInputs.strings().map { (id, value) -> id to JSONObject.quote(value) }
        var checked = 0
        for (type in listOf("controlAnswer", "controlConfirmed", "controlGone")) for (field in listOf("type", "token", "request", "playback", "accepted", "receipt")) for ((id, value) in values) {
            val fields = linkedMapOf("type" to JSONObject.quote(type), "token" to "\"frame123\"", "request" to "1", "playback" to "1", "accepted" to "true", "receipt" to receipt)
            fields[field] = value
            val data = PageMediaScript.PREFIX + fields.entries.joinToString(",", "{", "}") { (key, raw) -> JSONObject.quote(key) + ":" + raw }
            val intake = PageMediaIntake<String>()
            intake.offer("reply", PageMediaScript.PREFIX + """{"type":"media","token":"frame123","state":"playing","playback":1}""", 10, 10.0)
            val completions = ArrayList<Boolean>()
            val control = PageMediaControl<String>({ 10 }, { 10.0 }, { _, _ -> true })
            val result = intake.offer("reply", data, 10, 10.0)
            result?.message?.let { control.heard("reply", it) }
            assertNull("$type.$field $id", control.resumeUntil)
            assertTrue(completions.isEmpty())
            assertFalse(control.playingPending)
            checked++
        }
        assertTrue(checked > 100)
    }

    @Test
    fun sharedHostileReceiptFieldsStayBoundedWhenAnIssuedPauseCompletes() {
        val values = SharedHostileInputs.jsonValues()
        for (field in listOf("state", "playback", "systemPause", "title", "artist", "artwork", "position", "duration", "rate", "ended")) for ((id, value) in values) {
            val fields = linkedMapOf("state" to "\"paused\"", "playback" to "1", "systemPause" to "1", "title" to "\"Track\"", "artist" to "\"Artist\"", "artwork" to "\"https://img.example/art.png\"", "position" to "4", "duration" to "120", "rate" to "1", "ended" to "false")
            fields[field] = value
            val body = fields.entries.joinToString(",", "{", "}") { (key, raw) -> JSONObject.quote(key) + ":" + raw }
            val intake = PageMediaIntake<String>()
            val initial = intake.offer("reply", PageMediaScript.PREFIX + """{"type":"media","token":"frame123","state":"playing","playback":1}""", 10, 10.0)!!
            val control = PageMediaControl<String>({ 10 }, { 10.0 }, { _, _ -> true })
            control.start(initial.frame, false) { }
            val result = intake.offer("reply", PageMediaScript.PREFIX + """{"type":"controlAnswer","token":"frame123","request":1,"playback":1,"accepted":true,"receipt":$body}""", 10, 10.0)
            result?.message?.let { control.heard("reply", it) }
            if (control.resumeUntil == null) continue
            val report = control.view(initial.frame)!!.report
            assertEquals("$field $id", 1, report.playback)
            assertEquals(1, report.systemPause)
            assertEquals(PageMediaState.Paused, report.state)
            assertFalse(report.ended)
            for (text in listOf(report.title, report.artist)) {
                assertTrue(text.codePointCount(0, text.length) <= PageMediaMessage.LONGEST_TEXT)
                assertFalse(SharedHostileInputs.hasLoneSurrogate(text))
                assertFalse(text.any { it < ' ' || it in '\u007f'..'\u009f' })
            }
            report.artworkUrl?.let { assertTrue(URI(it).scheme.equals("https", ignoreCase = true)); assertNull(URI(it).rawUserInfo) }
            assertTrue(report.position.isFinite() && report.position >= 0 && report.position <= (report.duration ?: PageMediaMessage.LONGEST_DURATION))
            assertTrue(report.rate.isFinite() && report.rate in 0.0..PageMediaMessage.FASTEST_RATE)
        }
    }

    @Test
    fun ordinaryReportsRecoverADroppedRevocationOnlyForTheOwnedRequest() {
        val values = SharedHostileInputs.jsonValues() + SharedHostileInputs.strings().map { (id, value) -> id to JSONObject.quote(value) } + listOf("exact request" to "1", "other request" to "2")
        for ((id, raw) in values) {
            val intake = PageMediaIntake<String>()
            val control = PageMediaControl<String>({ 10 }, { 10.0 }, { _, _ -> true })
            fun hear(sender: String, body: String): PageMediaIntake.Heard<String>? {
                val result = intake.offer(sender, PageMediaScript.PREFIX + body, 10, 10.0)
                result?.message?.let { control.heard(sender, it) }
                return result
            }
            val initial = hear("player", """{"type":"media","token":"frame123","state":"playing","playback":1}""")
            assertTrue(control.start(initial?.frame, false) { })
            hear("player", """{"type":"controlAnswer","token":"frame123","request":1,"playback":1,"accepted":true,"receipt":{"state":"paused","playback":1,"systemPause":1}}""")
            hear("decoy", """{"type":"media","token":"decoy123","state":"paused","playback":9,"revokedPause":1}""")
            assertTrue(control.resumeUntil != null)
            hear("player", """{"type":"media","token":"frame123","state":"paused","playback":9,"revokedPause":$raw}""")
            assertEquals(id, raw.toDoubleOrNull() == 1.0, control.resumeUntil == null)
        }
    }
}
