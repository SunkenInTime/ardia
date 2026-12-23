(() => {
  if (window.__ardiaKeys) return;
  window.__ardiaKeys = true;
  const post = (kind, data) => window.webkit?.messageHandlers.ardia.postMessage({ kind, data });
  addEventListener("pointerdown", (event) => event.isTrusted && post("press", {}), {
    capture: true,
    passive: true,
  });
  document.addEventListener("ardia:floating-window", (event) => {
    const [width, height] = String(event.detail).split("x").map(Number);
    post("floatingWindow", { width, height });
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
})();
