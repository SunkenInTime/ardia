package com.ardia.browser

import java.util.UUID

internal class PageMediaDocument<R : Any>(
    private val clock: () -> Long,
    private val evaluate: (String) -> Unit,
    private val post: (R, String) -> Unit,
    private val later: (Long, () -> Unit) -> Unit,
    private val changed: () -> Unit,
    private val retire: (R) -> Unit,
    private val receive: (R, Boolean, String) -> Unit,
) {
    private class Frame(val document: String) {
        var probe: Probe? = null
        var admitted = false
        val queued = ArrayList<String>()
    }

    private class Probe(var due: Long) {
        var nonce: String? = null
            private set
        private var attempts = 0

        fun takeAttempt(now: Long): String? {
            if (attempts == ATTEMPTS) return null
            attempts++
            due = now + RETRY_MILLIS
            return nonce ?: UUID.randomUUID().toString().also { nonce = it }
        }
    }

    private val frames = mutableMapOf<R, Frame>()
    private val documents = mutableMapOf<String, R>()
    private val joins = PageMediaBudget.Joins<R>(perFrame = 2, perPage = MAX_FRAMES)
    private var main: R? = null
    private var mainProbe: Probe? = null
    private var wakePending = false
    private var nextBatchAt = 0L
    private var committed = false
    private var closed = false

    fun started() {
        if (closed) return
        clear()
        changed()
    }

    fun committed() {
        if (closed) return
        committed = true
        if (main == null && mainProbe == null) probeMain()
    }

    fun close() {
        closed = true
        clear()
    }

    private fun clear() {
        committed = false
        mainProbe = null
        main = null
        frames.clear()
        documents.clear()
        joins.clear()
    }

    fun admits(reply: R): Boolean = main === reply || frames[reply]?.admitted == true

    fun heard(reply: R, isMain: Boolean, data: String?): Boolean {
        if (data == null) return false
        if (data.startsWith(PREFIX)) {
            lifecycle(reply, isMain, data)
            return true
        }
        if (!data.startsWith(PageMediaScript.PREFIX) && !data.startsWith(PageSound.PREFIX)) return false
        if (data.length > MAX_REPORT_LENGTH) return true
        if (main === reply) {
            receive(reply, true, data)
        } else {
            val frame = frames[reply]
            if (frame?.admitted == true && frame.queued.size < MAX_QUEUED_REPORTS) {
                frame.queued += data
                if (frame.probe == null) probeFrame(frame)
            } else if (committed && main == null && mainProbe == null) {
                probeMain()
            }
        }
        return true
    }

    private fun lifecycle(reply: R, isMain: Boolean, data: String) {
        if (!isMain && data.startsWith(LEAVE)) {
            if (frames[reply]?.document == data.removePrefix(LEAVE)) forget(reply)
            return
        }
        if (isMain) {
            if (main === reply && data.startsWith(GONE)) {
                documents[data.removePrefix(GONE)]?.let(::forget)
                return
            }
            val nonce = mainProbe?.nonce ?: return
            if (main != null || data != MAIN_ANSWER + nonce) return
            main = reply
            mainProbe = null
            post(reply, REFRESH)
            val now = clock()
            for (frame in frames.values) frame.probe = Probe(now)
            schedule()
            return
        }
        if (data.startsWith(JOIN)) {
            register(reply, data.removePrefix(JOIN))
            return
        }
        val frame = frames[reply] ?: return
        val nonce = frame.probe?.nonce ?: return
        if (data != FRAME_ANSWER + nonce) return
        frame.probe = null
        if (!frame.admitted) {
            frame.admitted = true
            post(reply, REFRESH)
        }
        for (report in frame.queued) receive(reply, false, report)
        frame.queued.clear()
    }

    private fun register(reply: R, document: String) {
        if (!committed || !DOCUMENT_ID.matches(document) || document in documents || frames.size >= MAX_FRAMES) return
        if (!joins.allows(reply, clock())) return
        forget(reply)
        val frame = Frame(document)
        frames[reply] = frame
        documents[document] = reply
        if (main != null) probeFrame(frame)
    }

    private fun forget(reply: R) {
        val frame = frames.remove(reply) ?: return
        documents.remove(frame.document)
        if (frame.admitted) retire(reply)
    }

    private fun probeMain() {
        mainProbe = Probe(clock())
        schedule()
    }

    private fun probeFrame(frame: Frame) {
        frame.probe = Probe(clock())
        schedule()
    }

    private fun schedule() {
        if (wakePending || closed) return
        val now = clock()
        if (now >= nextBatchAt) dispatch(now)
        if (mainProbe == null && frames.values.none { it.probe != null }) return
        wakePending = true
        later(BATCH_MILLIS) {
            wakePending = false
            schedule()
        }
    }

    private fun dispatch(now: Long) {
        val commands = ArrayList<String>(BATCH_SIZE)
        val top = mainProbe
        if (top != null && top.due <= now) {
            val nonce = top.takeAttempt(now)
            if (nonce == null) mainProbe = null
            else commands += "window.$MAIN_PROBE?.('$nonce')"
        }
        val ready = frames.entries.filter { it.value.probe?.due?.let { due -> due <= now } == true }
            .sortedBy { it.value.probe?.due }
        for ((sender, frame) in ready.take(BATCH_SIZE - commands.size)) {
            val nonce = checkNotNull(frame.probe).takeAttempt(now)
            if (nonce == null) forget(sender)
            commands += "window.$FRAME_RELAY?.('${frame.document}', '${nonce.orEmpty()}')"
        }
        if (commands.isEmpty()) return
        nextBatchAt = now + BATCH_MILLIS
        evaluate(commands.joinToString("\n") { "try { $it } catch {}" })
    }

    companion object {
        private const val PREFIX = "ardiaMediaDocument:"
        private const val MAIN_PROBE = "__ardiaProbeMediaDocument"
        private const val FRAME_RELAY = "__ardiaRelayMediaDocument"
        private const val MAIN_ANSWER = PREFIX + "main:"
        private const val JOIN = PREFIX + "join:"
        private const val LEAVE = PREFIX + "leave:"
        private const val GONE = PREFIX + "gone:"
        private const val FRAME_ANSWER = PREFIX + "frame:"
        private const val FRAME_REQUEST = PREFIX + "request:"
        private const val FRAME_PROBE = PREFIX + "probe:"
        const val REFRESH = PREFIX + "refresh"
        private const val RETRY_MILLIS = 120L
        internal const val BATCH_MILLIS = 40L
        internal const val BATCH_SIZE = PageMediaFrames.REPORTING_FRAMES
        private const val ATTEMPTS = 3
        private const val MAX_FRAMES = PageMediaFrames.KNOWN_FRAMES + PageSound.MOST_FRAMES
        private val MAX_REPORT_LENGTH = PageMediaMessage.LONGEST_MESSAGE + PageMediaScript.PREFIX.length
        private const val MAX_QUEUED_REPORTS = 16
        private val DOCUMENT_ID = Regex("[a-f0-9]{32}")

        val script = """
(() => {
  const bridge = ardiaPage;
  const post = bridge.postMessage.bind(bridge);
  const listenToBridge = bridge.addEventListener.bind(bridge);
  const listen = EventTarget.prototype.addEventListener;
  const top = window.top;
  if (window === top) {
    const frames = new Map();
    const documents = new Map();
    const retire = (frame, id) => {
      frames.delete(frame);
      documents.delete(id);
      post("$GONE" + id);
    };
    Object.defineProperty(window, "$MAIN_PROBE", { value: (nonce) => post("$MAIN_ANSWER" + nonce) });
    Object.defineProperty(window, "$FRAME_RELAY", { value: (id, nonce) => {
      const frame = documents.get(id);
      if (!frame) return;
      if (frame.closed || frame.top !== window) retire(frame, id);
      else frame.postMessage("$FRAME_PROBE" + id + ":" + nonce, "*");
    } });
    listen.call(window, "message", (event) => {
      const frame = event.source;
      const data = event.data;
      if (!event.isTrusted || !frame || frame === window || frame.top !== window || typeof data !== "string") return;
      if (data.startsWith("$FRAME_REQUEST")) {
        const id = data.slice(${FRAME_REQUEST.length});
        if (!/^[a-f0-9]{32}$/.test(id)) return;
        const previous = frames.get(frame);
        if (previous === id || documents.has(id)) return;
        if (previous) retire(frame, previous);
        if (frames.size >= $MAX_FRAMES) return;
        frames.set(frame, id);
        documents.set(id, frame);
      } else if (data.startsWith("$GONE")) {
        const id = data.slice(${GONE.length});
        if (frames.get(frame) === id) retire(frame, id);
      }
    });
    new MutationObserver((records) => {
      if (!frames.size || !records.some((record) => record.removedNodes.length)) return;
      for (const [frame, id] of frames) {
        if (frame.closed || frame.top !== window) retire(frame, id);
      }
    }).observe(document, { subtree: true, childList: true });
    listen.call(window, "pagehide", () => {
      frames.clear();
      documents.clear();
    }, true);
  } else {
    const identifier = () => Array.from(crypto.getRandomValues(new Uint32Array(4)), (part) => part.toString(16).padStart(8, "0")).join("");
    let id = "";
    let ready = false;
    let retry;
    const ask = (attempt) => {
      if (ready || attempt === $ATTEMPTS) return;
      top.postMessage("$FRAME_REQUEST" + id, "*");
      post("$JOIN" + id);
      retry = setTimeout(() => ask(attempt + 1), $RETRY_MILLIS);
    };
    const join = () => {
      clearTimeout(retry);
      id = identifier();
      ready = false;
      ask(0);
    };
    listen.call(window, "message", (event) => {
      const data = event.data;
      const prefix = "$FRAME_PROBE" + id + ":";
      if (!id || !event.isTrusted || event.source !== top || typeof data !== "string" || !data.startsWith(prefix)) return;
      const nonce = data.slice(prefix.length);
      if (nonce) post("$FRAME_ANSWER" + nonce);
      else join();
    });
    listenToBridge("message", (event) => {
      if (!id || event.data !== "$REFRESH") return;
      ready = true;
      clearTimeout(retry);
    });
    listen.call(window, "pagehide", () => {
      clearTimeout(retry);
      post("$LEAVE" + id);
      top.postMessage("$GONE" + id, "*");
      id = "";
    }, true);
    listen.call(window, "pageshow", (event) => { if (event.persisted) join(); }, true);
    join();
  }
})();
""".trimIndent()
    }
}
