package com.ardia.browser

import java.util.concurrent.TimeUnit
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PageMediaDocumentTest {
    private class Browser {
        private data class Wake(val due: Long, val run: () -> Unit)

        private var now = 0L
        val posted = mutableListOf<Pair<Any, String>>()
        val scripts = mutableListOf<String>()
        val evaluations = mutableListOf<String>()
        val batches = mutableListOf<Pair<Long, Int>>()
        private val wakes = ArrayDeque<Wake>()
        var mostPendingWakes = 0
            private set
        var shownFrame: String? = null
        var shownTitle: String? = null
        val sound = PageSound<Any>({ _, _ -> }, { now }, {})
        val media = PageMediaPublisher<Any>(
            pageId = "page",
            isPrivate = false,
            clock = { now },
            wallClock = { now.toDouble() },
            timers = { _, _ -> },
            post = { reply, message -> posted += reply to message; true },
            heardBy = { _, report ->
                shownFrame = report.frame?.report?.token
                shownTitle = report.frame?.report?.title
            },
            emit = {},
            documentStarting = sound::reset,
        )
        val document = PageMediaDocument<Any>(
            clock = { now },
            evaluate = { script ->
                scripts += script
                val commands = script.lines()
                batches += now to commands.size
                evaluations += commands.map { it.substringBefore("')").substringAfterLast("'") }
            },
            post = { reply, message -> posted += reply to message },
            later = { delay, run ->
                wakes.addLast(Wake(now + delay, run))
                mostPendingWakes = maxOf(mostPendingWakes, wakes.size)
            },
            changed = media::documentChanged,
            retire = {
                media.forget(it)
                sound.forget(it)
            },
            receive = { reply, isMain, data -> if (!media.heard(data, reply, media.currentGeneration, isMain)) sound.heard(data, reply) },
        )

        fun start() {
            document.started()
            advance(1_001)
        }

        fun advance(millis: Long = PageMediaDocument.BATCH_MILLIS) {
            val end = now + millis
            while (wakes.firstOrNull()?.due?.let { it <= end } == true) {
                val wake = wakes.removeFirst()
                now = wake.due
                wake.run()
            }
            now = end
        }

        fun commit(top: Any) {
            document.committed()
            val nonce = evaluations.last()
            document.heard(top, true, "ardiaMediaDocument:main:$nonce")
        }

        fun join(frame: Any, id: String) {
            document.heard(frame, false, "ardiaMediaDocument:join:$id")
        }

        fun proveFrame(frame: Any, nonce: String = evaluations.last()) {
            document.heard(frame, false, "ardiaMediaDocument:frame:$nonce")
        }

        fun admitFrame(frame: Any) {
            join(frame, "a".repeat(32))
            advance()
            proveFrame(frame)
        }

        fun report(sender: Any, token: String, top: Boolean = true, prove: Boolean = true) {
            val before = evaluations.size
            document.heard(sender, top, PageMediaScript.PREFIX + """{"type":"media","token":"$token","state":"playing","plays":1,"hasVideo":true}""")
            if (!top && prove && document.admits(sender)) {
                advance()
                if (evaluations.size > before) proveFrame(sender)
            }
        }
    }

    @Test
    fun aRedirectCannotAcceptThePreviousDocumentsFirstReport() {
        val browser = Browser()
        val previous = Any()
        val current = Any()
        browser.start()
        browser.commit(previous)
        browser.start()
        browser.report(previous, "previous")
        assertNull(browser.shownFrame)
        browser.commit(current)
        browser.report(previous, "previous")
        assertNull(browser.shownFrame)
        browser.report(current, "current1")
        assertEquals("current1", browser.shownFrame)
    }

    @Test
    fun aSubframeThatAlreadySaidGoneCannotReportFromThePreviousPage() {
        val browser = Browser()
        val previous = Any()
        val player = Any()
        val current = Any()
        browser.start()
        browser.commit(previous)
        browser.report(player, "subframe", top = false)
        browser.admitFrame(player)
        browser.report(player, "subframe", top = false)
        assertEquals("subframe", browser.shownFrame)
        browser.document.heard(player, false, PageMediaScript.PREFIX + """{"type":"gone","token":"subframe"}""")

        browser.start()
        browser.document.committed()
        val abandonedProof = browser.evaluations.last()
        browser.start()
        browser.document.committed()
        browser.document.heard(previous, true, "ardiaMediaDocument:main:$abandonedProof")
        browser.report(player, "subframe", top = false)
        assertNull(browser.shownFrame)
        browser.document.heard(player, false, "ardiaMediaDocument:main:" + browser.evaluations.last())
        browser.commit(current)
        browser.posted.clear()
        browser.document.heard(player, false, "ardiaMediaDocument:frame:$abandonedProof")
        browser.report(player, "subframe", top = false)
        assertNull(browser.shownFrame)
        assertTrue(browser.posted.none { it.first === player })
    }

    @Test
    fun aPreviousDocumentStaysRefusedPastTheOldRetirementLimit() {
        val browser = Browser()
        val oldest = Any()
        browser.start()
        browser.commit(oldest)
        browser.report(oldest, "oldframe")
        for (index in 0..64) {
            val current = Any()
            browser.start()
            browser.commit(current)
            browser.report(current, "frame" + index.toString().padStart(3, '0'))
        }
        browser.start()
        browser.commit(Any())
        browser.report(oldest, "oldframe")
        assertNull(browser.shownFrame)
        assertFalse(browser.media.command("pause", null))
    }

    @Test
    fun aLateSoundReportCannotClaimAnErrorPageOrItsReplacement() {
        val browser = Browser()
        val previous = Any()
        browser.start()
        browser.commit(previous)
        browser.document.heard(previous, true, "sound:1")
        assertTrue(browser.sound.isSounding)

        browser.start()
        browser.document.heard(previous, true, "sound:1")
        assertFalse(browser.sound.isSounding)
        val replacement = Any()
        browser.start()
        browser.commit(replacement)
        browser.document.heard(previous, true, "sound:1")
        assertFalse(browser.sound.isSounding)
        browser.document.heard(replacement, true, "sound:1")
        assertTrue(browser.sound.isSounding)
    }

    @Test
    fun aRestoredDocumentCanUseItsOriginalProxyAndFrameToken() {
        val browser = Browser()
        val restored = Any()
        browser.start()
        browser.commit(restored)
        browser.report(restored, "restored")
        assertEquals("restored", browser.shownFrame)

        browser.start()
        browser.commit(Any())
        browser.report(restored, "restored")
        assertNull(browser.shownFrame)

        browser.start()
        browser.commit(restored)
        browser.report(restored, "restored")
        assertEquals("restored", browser.shownFrame)
        assertTrue(browser.media.command("pause", null))
        assertTrue(browser.posted.last().first === restored)
    }

    @Test
    fun aReloadedIframeCannotPublishAfterItRetires() {
        val browser = Browser()
        val previous = Any()
        browser.start()
        browser.commit(Any())
        browser.admitFrame(previous)
        browser.report(previous, "oldframe", top = false)
        val before = browser.evaluations.size
        browser.document.heard(previous, false, "sound:1")
        browser.advance()
        assertTrue(browser.evaluations.size > before)
        val delayed = browser.evaluations.last()
        browser.document.heard(previous, false, "ardiaMediaDocument:leave:" + "a".repeat(32))
        browser.proveFrame(previous, delayed)
        browser.document.heard(previous, false, "sound:1")
        browser.report(previous, "oldframe", top = false)
        assertFalse(browser.sound.isSounding)
        assertNull(browser.shownFrame)

        val replacement = Any()
        browser.join(replacement, "b".repeat(32))
        browser.advance()
        browser.proveFrame(replacement, delayed)
        assertFalse(browser.document.admits(replacement))
        browser.proveFrame(replacement)
        browser.report(replacement, "newframe", top = false)
        assertEquals("newframe", browser.shownFrame)
    }

    @Test
    fun aRemovedIframeCannotUseAPendingProofAfterARetry() {
        val browser = Browser()
        val top = Any()
        val previous = Any()
        val document = "a".repeat(32)
        browser.start()
        browser.commit(top)
        browser.join(previous, document)
        browser.advance()
        val first = browser.evaluations.last()
        val before = browser.evaluations.size
        browser.advance(240)
        assertEquals(before + 2, browser.evaluations.size)
        assertEquals(first, browser.evaluations.last())
        browser.document.heard(top, true, "ardiaMediaDocument:gone:$document")
        browser.proveFrame(previous, first)
        browser.document.heard(previous, false, "sound:1")
        assertFalse(browser.document.admits(previous))
        assertFalse(browser.sound.isSounding)
        browser.advance(1_000)
        assertEquals(first, browser.evaluations.last())
    }

    @Test
    fun iframeJoinFloodsAreBoundedPerProxyAndPerPage() {
        val browser = Browser()
        val sender = Any()
        fun id(number: Int) = number.toString(16).padStart(32, '0')
        browser.start()
        browser.commit(Any())
        val evaluations = browser.evaluations.size

        browser.join(sender, id(0))
        browser.advance()
        browser.document.heard(sender, false, "ardiaMediaDocument:leave:${id(0)}")
        browser.join(sender, id(1))
        browser.advance()
        browser.proveFrame(sender)
        repeat(128) { browser.join(sender, id(it + 2)) }
        browser.advance()
        assertEquals(evaluations + 2, browser.evaluations.size)
        assertTrue(browser.document.admits(sender))

        repeat(78) {
            val other = Any()
            val document = id(it + 256)
            browser.document.heard(other, false, "ardiaMediaDocument:join:$document")
            browser.document.heard(other, false, "ardiaMediaDocument:leave:$document")
        }
        val before = browser.evaluations.size
        browser.join(Any(), id(511))
        browser.advance()
        assertEquals(before, browser.evaluations.size)

        browser.advance(PageMediaBudget.WINDOW_MS)
        browser.join(sender, id(512))
        assertEquals(before + 1, browser.evaluations.size)
        browser.proveFrame(sender)
        browser.report(sender, "recovered", top = false)
        assertEquals("recovered", browser.shownFrame)
    }

    @Test
    fun documentChallengesShareBoundedBatchesAndOneWake() {
        val browser = Browser()
        val sender = Any()
        browser.start()
        browser.commit(Any())
        browser.admitFrame(sender)
        val previousProof = browser.evaluations.last()
        val initialBatches = browser.batches.size
        repeat(32) {
            browser.document.heard(sender, false, "sound:1")
            browser.proveFrame(sender)
        }
        assertEquals(initialBatches, browser.batches.size)
        assertFalse(browser.sound.isSounding)
        browser.advance()
        assertEquals(initialBatches + 1, browser.batches.size)
        browser.proveFrame(sender, previousProof)
        assertFalse(browser.sound.isSounding)
        browser.proveFrame(sender)
        assertTrue(browser.sound.isSounding)

        val arrivals = List(PageMediaDocument.BATCH_SIZE + 2) { Any() }
        fun id(index: Int) = (index + 1).toString(16).padStart(32, '0')
        arrivals.forEachIndexed { index, reply -> browser.join(reply, id(index)) }
        browser.advance()
        assertEquals(PageMediaDocument.BATCH_SIZE, browser.batches.last().second)
        browser.document.heard(arrivals.last(), false, "ardiaMediaDocument:leave:${id(arrivals.lastIndex)}")
        browser.advance()
        assertEquals(1, browser.batches.last().second)
        arrivals.forEachIndexed { index, reply ->
            browser.document.heard(reply, false, "ardiaMediaDocument:leave:${id(index)}")
        }

        browser.advance(1_000)
        val idleBatches = browser.batches.size
        browser.document.heard(sender, false, "sound:0")
        assertEquals(idleBatches + 1, browser.batches.size)
        browser.proveFrame(sender)
        assertFalse(browser.sound.isSounding)
        assertEquals(1, browser.mostPendingWakes)
        assertTrue(browser.batches.zipWithNext().all { (before, after) ->
            after.first - before.first >= PageMediaDocument.BATCH_MILLIS
        })
    }

    @Test
    fun hostileMediaAndSoundInputsReachOnlyTheAdmittedSink() {
        val strings = SharedHostileInputs.strings()
        val values = SharedHostileInputs.jsonValues()
        val documentId = "a".repeat(32)
        assertTrue(strings.size > 50)
        for ((id, value) in strings + values) {
            val browser = Browser()
            val top = Any()
            val admitted = Any()
            val stranger = Any()
            browser.start()
            browser.commit(top)
            val scriptsBeforeJoin = browser.scripts.size
            browser.join(stranger, value)
            browser.advance()
            assertEquals(id, scriptsBeforeJoin, browser.scripts.size)
            browser.join(admitted, documentId)
            browser.advance()
            assertEquals(id, scriptsBeforeJoin + 1, browser.scripts.size)
            assertTrue(id, browser.scripts.last().contains("__ardiaRelayMediaDocument?.('$documentId',"))
            browser.proveFrame(admitted)
            val data = PageMediaScript.PREFIX + JSONObject()
                .put("type", "media")
                .put("state", "playing")
                .put("token", "testframe")
                .put("title", value)
                .toString()
            browser.document.heard(stranger, false, data)
            browser.document.heard(stranger, false, PageSound.PREFIX + value)
            assertNull(id, browser.shownFrame)
            assertFalse(id, browser.sound.isSounding)
            browser.document.heard(admitted, false, data)
            browser.document.heard(admitted, false, PageSound.PREFIX + value)
            browser.advance()
            browser.proveFrame(admitted)
            val report = (PageMediaMessage.parse(data) as? PageMediaMessage.Report)?.report
            assertEquals(id, report?.token, browser.shownFrame)
            assertEquals(id, report?.title, browser.shownTitle)
            assertEquals(id, value == "1", browser.sound.isSounding)
        }
    }

    @Test
    fun theDocumentScriptChallengesOnlyTheCurrentIframe() {
        val driver = """
            const vm = require("node:vm");
            const { webcrypto } = require("node:crypto");
            const script = process.argv[1];
            const prefix = "ardiaMediaDocument:";
            const messages = [];
            const root = {};
            root.top = root;
            const frame = { top: root, closed: false };
            class Target {
              addEventListener(name, listener) {
                (this.events ??= {})[name] = listener;
              }
            }
            class Observer {
              observe() {}
            }
            function run(window, label) {
              const bridge = new Target();
              bridge.postMessage = (data) => messages.push({ label, data });
              vm.runInNewContext(script, {
                window, ardiaPage: bridge, EventTarget: Target, MutationObserver: Observer,
                document: {}, crypto: webcrypto, setTimeout: () => 1, clearTimeout: () => {}
              });
              return messages.find(({label: from, data}) => from === label && data.startsWith(prefix + "join:"))
                ?.data.slice((prefix + "join:").length);
            }
            function attach(label) {
              const parent = {
                postMessage(data) {
                  root.events.message({ data, source: frame, isTrusted: true });
                }
              };
              const child = { top: parent };
              frame.postMessage = (data) => child.events.message({ data, source: parent, isTrusted: true });
              return { child, id: run(child, label) };
            }
            run(root, "top");
            root.__ardiaProbeMediaDocument("top-nonce");
            const previous = attach("old");
            root.__ardiaRelayMediaDocument(previous.id, "old-nonce");
            previous.child.events.pagehide();
            const current = attach("new");
            root.__ardiaRelayMediaDocument(previous.id, "abandoned-nonce");
            root.__ardiaRelayMediaDocument(current.id, "new-nonce");
            frame.closed = true;
            root.__ardiaRelayMediaDocument(current.id, "removed-nonce");
            console.log(JSON.stringify({ messages, oldId: previous.id, newId: current.id }));
        """.trimIndent()
        val process = ProcessBuilder("node", "-e", driver, PageMediaDocument.script)
            .redirectErrorStream(true).start()
        val exited = process.waitFor(15, TimeUnit.SECONDS)
        if (!exited) process.destroyForcibly()
        assertTrue("document script finished", exited)
        val output = process.inputStream.bufferedReader().use { it.readText() }
        assertEquals(output, 0, process.exitValue())
        val result = JSONObject(output)
        val old = result.getString("oldId")
        val fresh = result.getString("newId")
        val events = result.getJSONArray("messages")
        val posted = List(events.length()) { index ->
            val row = events.getJSONObject(index)
            row.getString("label") to row.getString("data")
        }
        assertEquals(listOf(
            "top" to "ardiaMediaDocument:main:top-nonce",
            "old" to "ardiaMediaDocument:join:$old",
            "old" to "ardiaMediaDocument:frame:old-nonce",
            "old" to "ardiaMediaDocument:leave:$old",
            "top" to "ardiaMediaDocument:gone:$old",
            "new" to "ardiaMediaDocument:join:$fresh",
            "new" to "ardiaMediaDocument:frame:new-nonce",
            "top" to "ardiaMediaDocument:gone:$fresh",
        ), posted)
    }
}
