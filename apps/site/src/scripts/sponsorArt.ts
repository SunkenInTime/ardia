const reducedMotion = matchMedia("(prefers-reduced-motion: reduce)");

for (const art of document.querySelectorAll<SVGSVGElement>("[data-sponsor-art]")) {
  const link = art.closest("a");
  if (!link) continue;
  const eyelid = art.querySelector<SVGAnimationElement>("animateTransform");
  let frame = 0;
  let lastStrike: { x: number; y: number } | undefined;

  function respond(x: number, y: number) {
    if (reducedMotion.matches) return;
    if (eyelid) {
      art.style.setProperty("--look-x", `${(x - .7) * 46}px`);
      art.style.setProperty("--look-y", `${(y - .5) * 15}px`);
      return;
    }
    if (art.hasAttribute("data-play")) return;
    if (lastStrike && Math.hypot(x - lastStrike.x, y - lastStrike.y) < .1) return;
    lastStrike = { x, y };
    art.setAttribute("data-play", "");
  }

  function track(event: PointerEvent) {
    if (reducedMotion.matches) return;
    cancelAnimationFrame(frame);
    frame = requestAnimationFrame(() => {
      const rect = art.getBoundingClientRect();
      const x = (event.clientX - rect.left) / rect.width;
      const y = (event.clientY - rect.top) / rect.height;
      if (x < 0 || x > 1 || y < 0 || y > 1) return reset();
      respond(x, y);
    });
  }

  function blink() {
    if (!reducedMotion.matches && art.getClientRects().length) eyelid?.beginElement();
  }

  function reset() {
    cancelAnimationFrame(frame);
    lastStrike = undefined;
    art.removeAttribute("data-play");
    art.style.removeProperty("--look-x");
    art.style.removeProperty("--look-y");
  }

  art.addEventListener("animationend", event => {
    if ((event.target as Element).matches(".hammer, .verdict")) art.removeAttribute("data-play");
  });
  art.addEventListener("pointerenter", blink);
  art.addEventListener("pointerenter", track);
  art.addEventListener("pointermove", track);
  art.addEventListener("pointerdown", track);
  art.addEventListener("pointerleave", reset);
  art.addEventListener("pointercancel", reset);
  link.addEventListener("focus", () => {
    if (!link.matches(":focus-visible") || !art.getClientRects().length) return;
    blink();
    respond(.9, .4);
  });
  link.addEventListener("blur", reset);
  reducedMotion.addEventListener("change", reset);
}
