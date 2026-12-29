package com.ardia.browser

import android.content.res.AssetManager

object PageMediaScript {
    const val PREFIX = "ardiaMedia:"
    const val ASSET = "ardia-page-media.js"
    private const val TRANSPORT_PLACEHOLDER = "__ARDIA_MEDIA_TRANSPORT__"
    private const val KEEPS_PLAYING_PLACEHOLDER = "__ARDIA_MEDIA_KEEPS_PLAYING__"
    private const val PAUSED_HOLD_PLACEHOLDER = "__ARDIA_MEDIA_PAUSED_HOLD_MS__"
    private const val PAUSED_HOLD_MS = SoundHold.GRACE_MILLIS

    val transport: String = """
(() => {
  if (Object.prototype.hasOwnProperty.call(window, "__ardiaMediaBridge") || typeof ardiaPage === "undefined") return null;
  const bridge = ardiaPage;
  if (!bridge || typeof bridge.postMessage !== "function" || typeof bridge.addEventListener !== "function") return null;
  const post = bridge.postMessage.bind(bridge);
  const listenTo = bridge.addEventListener.bind(bridge);
  const stringify = JSON.stringify;
  const parse = JSON.parse;
  const prefix = "$PREFIX";
  Object.defineProperty(window, "__ardiaMediaBridge", { value: true, configurable: false, enumerable: false, writable: false });
  let soundPaused = null;
  let frame = null;
  listenTo("message", (event) => {
    if (soundPaused && event && event.data === "${PageSound.PAUSE_MESSAGE}") soundPaused();
  });
  return {
    post: (body) => { frame = body.token; post(prefix + stringify(body)); },
    claimsHiddenPauses: true,
    soundPaused: (handler) => { soundPaused = handler; },
    listen: (command) => listenTo("message", (event) => {
      const data = event && typeof event.data === "string" ? event.data : "";
      if (data === "${PageMediaDocument.REFRESH}") { if (frame !== null) command(frame, "report"); return; }
      if (!data.startsWith(prefix)) return;
      let order = null;
      try { order = parse(data.slice(prefix.length)); } catch (_) { return; }
      if (!order || typeof order !== "object") return;
      const value = command(order.token, order.name, order.seconds, order.stamp, order.clock, undefined, order.request, order.deadline, order.element, order.scope, order.action);
      if (typeof order.request === "number" && order.name !== "cancelSystem" && order.name !== "confirmSystem") {
        const reply = (settled) => post(prefix + stringify({ type: "controlAnswer", token: order.token, request: order.request, playback: order.stamp, accepted: settled === true || !!(settled && settled.accepted === true), receipt: settled && settled.receipt }));
        if (value && typeof value.then === "function") value.then(reply, () => reply(false));
        else reply(value);
        return;
      }
      if (typeof order.answer !== "number") return;
      const reply = (settled) => post(prefix + stringify({ type: "answer", token: order.token, answer: order.answer, value: typeof settled === "number" ? settled : settled === true ? 1 : 0 }));
      if (value && typeof value.then === "function") value.then(reply, () => reply(0));
      else reply(value);
    }),
  };
})()
""".trim()

    fun source(core: String, keepsPlaying: Boolean, controls: String): String? {
        if (!core.contains(TRANSPORT_PLACEHOLDER)) return null
        return core
            .replace("__ARDIA_MEDIA_CONTROLS__", controls)
            .replace(TRANSPORT_PLACEHOLDER, transport)
            .replace(KEEPS_PLAYING_PLACEHOLDER, keepsPlaying.toString())
            .replace(PAUSED_HOLD_PLACEHOLDER, PAUSED_HOLD_MS.toString())
    }

    @Volatile
    private var loadedControls: String? = null

    @Volatile
    private var loaded: String? = null

    fun load(assets: AssetManager, keepsPlaying: Boolean): String? {
        val core = loaded ?: runCatching { assets.open(ASSET).bufferedReader().use { it.readText() } }.getOrNull()?.also { loaded = it } ?: return null
        val controls = loadedControls ?: runCatching { assets.open("ardia-page-media-controls.js").bufferedReader().use { it.readText() } }.getOrNull()?.also { loadedControls = it } ?: return null
        return source(core, keepsPlaying, controls)
    }
}
