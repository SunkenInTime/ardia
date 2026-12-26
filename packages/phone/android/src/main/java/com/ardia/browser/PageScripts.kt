package com.ardia.browser

import android.content.res.AssetManager

object PageScripts {
    const val BRIDGE_NAME = "ardiaPage"
    const val NIGHT_SHADE_MESSAGE = "nightShade"
    const val NIGHT_SHADE_VERDICT_MESSAGE = "nightShadeVerdict:"

    fun mainFrameOnly(script: String): String = "if (window === window.top) {\n$script\n}"

    fun filterBundle(start: List<String>, end: List<String>): String? {
        if (start.isEmpty() && end.isEmpty()) return null
        val builder = StringBuilder("(() => {\n")
        if (start.isNotEmpty()) {
            builder.append("if (window === window.top) {\n")
            for (script in start) builder.append("try {\n").append(script).append("\n} catch (error) {}\n")
            builder.append("}\n")
        }
        if (end.isNotEmpty()) {
            builder.append("const runAtDocumentEnd = () => {\n")
            for (script in end) builder.append("try {\n").append(script).append("\n} catch (error) {}\n")
            builder.append("};\n")
            builder.append("if (document.readyState === \"loading\") document.addEventListener(\"DOMContentLoaded\", runAtDocumentEnd, { once: true });\n")
            builder.append("else runAtDocumentEnd();\n")
        }
        return builder.append("})();").toString()
    }

    const val DESKTOP_LAYOUT_WIDTH = 980

    val desktopViewport: String = """
(() => {
  if (window !== window.top || window.__ardiaDesktopViewport) return;
  window.__ardiaDesktopViewport = true;
  const root = document.documentElement;
  const view = window.visualViewport;
  const trace = {
    start: { rootWidth: root ? root.scrollWidth : 0, innerWidth: window.innerWidth, viewportWidth: view ? view.width : null, viewportScale: view ? view.scale : null, screenWidth: window.screen ? window.screen.width : null },
    rewrites: [],
  };
  window.__ardiaDesktopTrace = trace;
  const isViewport = (node) => node.nodeType === 1 && node.tagName === "META" && (node.getAttribute("name") || "").toLowerCase() === "viewport";
  const desktopContent = (declared) => {
    const width = /(?:^|[,;\s])width\s*=\s*(\d+)/i.exec(declared || "");
    const layout = Math.max($DESKTOP_LAYOUT_WIDTH, width ? Number(width[1]) : 0);
    const screenWidth = Number(window.screen && window.screen.width);
    const scale = screenWidth > 0 && isFinite(screenWidth) ? Math.min(1, Math.max(0.1, screenWidth / layout)) : 0;
    return "width=" + layout + (scale > 0 ? ", initial-scale=" + scale.toFixed(4) : "");
  };
  const pin = (meta) => {
    const content = meta.getAttribute("content") || "";
    const wanted = desktopContent(content);
    if (content === wanted) return;
    if (trace.rewrites.length < 20) trace.rewrites.push({ before: content, after: wanted });
    meta.setAttribute("content", wanted);
  };
  new MutationObserver((records) => {
    for (const record of records) {
      if (record.type === "attributes") { if (isViewport(record.target)) pin(record.target); continue; }
      for (const node of record.addedNodes) if (isViewport(node)) pin(node);
    }
  }).observe(document, { childList: true, subtree: true, attributes: true, attributeFilter: ["content", "name"] });
  for (const meta of document.getElementsByTagName("meta")) if (isViewport(meta)) pin(meta);
})();
""".trim()

    val allowPinchZoom: String = """
(() => {
  if (window !== window.top || window.__ardiaAllowPinchZoom) return;
  window.__ardiaAllowPinchZoom = true;
  const isViewport = (node) => node && node.nodeType === 1 && (node.tagName || "").toUpperCase() === "META" && (node.getAttribute("name") || "").toLowerCase() === "viewport";
  const allowsScaling = (raw) => {
    const lower = raw.toLowerCase();
    if (lower === "yes") return true;
    const value = Number(lower);
    return Number.isFinite(value) && value > 0;
  };
  const parseScale = (raw) => {
    const lower = raw.toLowerCase();
    if (lower === "yes") return 1;
    if (lower === "no") return 0;
    return Number(lower);
  };
  const unlockContent = (declared) => {
    const pairs = [];
    let initialScale = 1;
    const token = /([^,;\s=]+)(?:\s*=\s*([^,;\s]*))?/g;
    let match;
    while ((match = token.exec(declared)) !== null) {
      const key = match[1];
      const lowerKey = key.toLowerCase();
      const hasValue = match[2] !== undefined;
      const value = hasValue ? match[2] : "";
      if (lowerKey === "initial-scale" && hasValue) {
        const parsed = parseScale(value);
        if (Number.isFinite(parsed) && parsed > 0) initialScale = parsed;
      }
      pairs.push([key, lowerKey, hasValue, value]);
    }
    const minMaximum = Math.max(1, initialScale);
    let changed = false;
    const kept = [];
    for (const [key, lowerKey, hasValue, value] of pairs) {
      if (lowerKey === "user-scalable" && !allowsScaling(value)) {
        changed = true;
        continue;
      }
      if (lowerKey === "maximum-scale" && hasValue) {
        const parsed = parseScale(value);
        if (Number.isFinite(parsed) && parsed <= minMaximum) {
          changed = true;
          continue;
        }
      }
      kept.push(hasValue ? key + "=" + value : key);
    }
    return changed ? kept.join(", ") : null;
  };
  const unlock = (meta) => {
    const content = meta.getAttribute("content");
    if (!content) return;
    const updated = unlockContent(content);
    if (updated !== null && updated !== content) meta.setAttribute("content", updated);
  };
  const scan = (node) => {
    if (isViewport(node)) {
      unlock(node);
      return;
    }
    if (node && node.nodeType === 1 && node.getElementsByTagName) {
      for (const meta of node.getElementsByTagName("meta")) if (isViewport(meta)) unlock(meta);
    }
  };
  const scanDocument = () => {
    for (const meta of document.getElementsByTagName("meta")) if (isViewport(meta)) unlock(meta);
  };
  new MutationObserver((records) => {
    for (const record of records) {
      if (record.type === "attributes") {
        if (isViewport(record.target)) unlock(record.target);
        continue;
      }
      for (const node of record.addedNodes) scan(node);
    }
  }).observe(document, { childList: true, subtree: true, attributes: true, attributeFilter: ["content", "name"] });
  scanDocument();
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", scanDocument, { once: true });
})();
""".trim()

    fun nightShadeState(mode: NightShadeMode, verdict: NightShadeVerdict?): String = "${mode.raw} ${verdict?.raw ?: "unknown"}"

    fun nightShadeAtStart(script: String, host: String?, mode: NightShadeMode, verdict: NightShadeVerdict?): String {
        val baked = "{\"host\":${host?.let(org.json.JSONObject::quote) ?: "null"},\"mode\":\"${mode.raw}\",\"verdict\":\"${verdict?.raw ?: "unknown"}\"}"
        return mainFrameOnly("(${script.trim()})($baked);")
    }

    fun nightShadeVerdict(message: String?): NightShadeVerdict? =
        message?.takeIf { it.startsWith(NIGHT_SHADE_VERDICT_MESSAGE) }?.let { NightShadeVerdict.of(it.removePrefix(NIGHT_SHADE_VERDICT_MESSAGE)) }

    fun nightShadeCall(mode: NightShadeMode): String = "window.__ardiaNightShade && window.__ardiaNightShade(\"${mode.raw}\")"

    fun readerCall(readerScript: String): String = "(() => {\n$readerScript\n})()"

    fun decodeEvaluationResult(result: String?): String? {
        if (result == null || result == "null" || result == "undefined") return null
        return runCatching { org.json.JSONTokener(result).nextValue() as? String }.getOrNull()
    }
}

internal class PageScriptSources(private val assets: AssetManager) {
    val nightShade: String by lazy { read("night-shade.js") }
    val reader: String by lazy { read("readable-content.js") }
    val pageLook: String by lazy { read("page-look.js") }

    fun preload() {
        nightShade
        pageLook
        reader
    }

    private fun read(name: String): String = assets.open("ardia-browser/$name").bufferedReader().use { it.readText() }
}
