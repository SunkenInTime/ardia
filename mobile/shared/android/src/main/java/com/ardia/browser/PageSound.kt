package com.ardia.browser

internal class PageSound<F : Any>(private val tell: (F, String) -> Unit, private val now: () -> Long, private val changed: () -> Unit) {
    private val soundingFrames = LinkedHashMap<F, Long>()

    val isSounding: Boolean get() = soundingFrames.isNotEmpty()

    fun heard(data: String?, frame: F): Boolean {
        if (data == null || !data.startsWith(PREFIX)) return false
        val before = isSounding
        when (data.removePrefix(PREFIX)) {
            SOUNDING -> if (frame in soundingFrames || soundingFrames.size < MOST_FRAMES) soundingFrames[frame] = now()
            QUIET -> soundingFrames.remove(frame)
        }
        if (isSounding != before) changed()
        return true
    }

    fun pause() {
        if (soundingFrames.isEmpty()) return
        val frames = soundingFrames.keys.toList()
        soundingFrames.clear()
        for (frame in frames) runCatching { tell(frame, PREFIX + PAUSE) }
        changed()
    }

    fun forget(frame: F) {
        heard(PREFIX + QUIET, frame)
    }

    fun forgetSilentFrames() {
        if (soundingFrames.isEmpty()) return
        val oldestKept = now() - SILENT_AFTER_MILLIS
        soundingFrames.values.removeAll { it < oldestKept }
        if (soundingFrames.isEmpty()) changed()
    }

    fun reset() {
        if (soundingFrames.isEmpty()) return
        soundingFrames.clear()
        changed()
    }

    companion object {
        const val PREFIX = "sound:"
        const val MOST_FRAMES = 64
        private const val SOUNDING = "1"
        private const val QUIET = "0"
        private const val PAUSE = "pause"
        const val PAUSE_MESSAGE = PREFIX + PAUSE
        private const val RECHECK_MILLIS = 5_000
        const val SILENT_AFTER_MILLIS = 90_000L

        val script: String = """
(() => {
  if (window.__ardiaSound || typeof ardiaPage === "undefined" || typeof HTMLMediaElement === "undefined") return;
  Object.defineProperty(window, "__ardiaSound", { value: true });
  const bridge = ardiaPage;
  const prefix = "$PREFIX";
  const play = HTMLMediaElement.prototype.play;
  const pause = HTMLMediaElement.prototype.pause;
  const listen = EventTarget.prototype.addEventListener;
  const watched = new WeakSet();
  const sounding = new Set();
  let said = "$QUIET";
  let recheck = 0;
  const audible = (media) => !media.paused && !media.ended && !media.muted && media.volume > 0 && !media.error;
  const say = (always) => {
    for (const media of Array.from(sounding)) if (!audible(media)) sounding.delete(media);
    const playing = sounding.size > 0;
    const now = playing ? "$SOUNDING" : "$QUIET";
    if (playing && !recheck) recheck = setInterval(() => say(true), $RECHECK_MILLIS);
    if (!playing && recheck) { clearInterval(recheck); recheck = 0; }
    if (now === said && always !== true) return;
    said = now;
    try { bridge.postMessage(prefix + now); } catch (error) {}
  };
  const heard = (event) => {
    const media = event.target;
    if (!(media instanceof HTMLMediaElement)) return;
    watch(media);
    if (audible(media)) sounding.add(media);
    say();
  };
  const names = ["play", "playing", "pause", "ended", "emptied", "volumechange", "error"];
  const watch = (media) => {
    if (watched.has(media)) return;
    watched.add(media);
    for (const name of names) listen.call(media, name, heard);
  };
  const listenIn = (tree) => { for (const name of names) listen.call(tree, name, heard, true); };
  listenIn(document);
  const attachShadow = typeof Element === "undefined" ? undefined : Element.prototype.attachShadow;
  if (attachShadow) Element.prototype.attachShadow = function (options) {
    const tree = attachShadow.apply(this, arguments);
    try { listenIn(tree); } catch (error) {}
    return tree;
  };
  HTMLMediaElement.prototype.play = function () { try { watch(this); } catch (error) {} return play.apply(this, arguments); };
  bridge.addEventListener("message", (event) => {
    if (event.data === "${PageMediaDocument.REFRESH}") { say(true); return; }
    if (event.data !== prefix + "$PAUSE") return;
    for (const media of Array.from(sounding)) {
      if (!audible(media)) continue;
      try { pause.call(media); } catch (error) {}
    }
    say(true);
  });
  addEventListener("pagehide", () => { sounding.clear(); say(); });
  addEventListener("pageshow", (event) => { if (event.persisted) say(true); });
})();
""".trim()
    }
}
