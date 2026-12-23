(() => {
  const host = window.chrome && window.chrome.webview;
  if (!host) return;
  const post = (kind, data) => host.postMessage(JSON.stringify({ kind, data }));
  try {
    delete window.chrome.webview;
  } catch {}
  if (window.top !== window) return;
  addEventListener("pointerdown", (event) => event.isTrusted && post("press", {}), {
    capture: true,
    passive: true,
  });
  addEventListener("keydown", (event) => {
    const command = event.ctrlKey || event.altKey || event.metaKey;
    const func = event.keyCode >= 112 && event.keyCode <= 135;
    if (!event.isTrusted || event.isComposing || event.getModifierState("AltGraph")) return;
    if (!command && !func && event.key !== "Escape") return;
    setTimeout(() => {
      if (event.defaultPrevented) return;
      post("key", {
        code: event.keyCode,
        key: event.key.length === 1 ? event.key : "",
        ctrl: event.ctrlKey,
        alt: event.altKey,
        shift: event.shiftKey,
        meta: event.metaKey,
        repeat: event.repeat,
      });
    });
  });
  let told;
  const hex = (color) => {
    const pen = document.createElement("canvas").getContext("2d");
    if (!pen || !CSS.supports("color", color)) return null;
    pen.fillStyle = color;
    return /^#[0-9a-f]{6}$/i.test(pen.fillStyle) ? pen.fillStyle.toUpperCase() : null;
  };
  const tell = () => {
    const meta = [...document.querySelectorAll('meta[name="theme-color" i]')].find(
      (tag) => tag.content && (!tag.media || matchMedia(tag.media).matches),
    );
    const color = meta ? hex(meta.content.trim()) : null;
    if (color === told) return;
    told = color;
    post("theme", color ? { color, source: "meta" } : null);
  };
  const watch = () => {
    tell();
    if (document.head) {
      new MutationObserver(tell).observe(document.head, {
        childList: true,
        subtree: true,
        attributes: true,
        attributeFilter: ["content", "media", "name"],
      });
    }
    matchMedia("(prefers-color-scheme: dark)").addEventListener("change", tell);
  };
  if (document.readyState === "loading") addEventListener("DOMContentLoaded", watch, { once: true });
  else watch();
})();
