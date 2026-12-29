(() => {
  const marker = Symbol.for("ardia.videoButton");
  if (window[marker]) return;
  Object.defineProperty(window, marker, { value: true, configurable: false, enumerable: false, writable: false });

  const PLAYER = Symbol.for("ardia.videoPlayer");
  const POP_OUT = Symbol.for("ardia.videoPopOut");
  const NATIVE_FLOAT = __ARDIA_NATIVE_FLOAT__;
  const SHOWN_MS = 3000;
  const NARROWEST = 200;
  const SHORTEST = 112;
  const INSET = 8;
  const SIZE = 40;
  const GAP = 10;
  const SVG = "http://www.w3.org/2000/svg";
  const EXPAND_PATH = "M4.5 10V4.5H10M4.5 4.5l6 6M19.5 14v5.5H14M19.5 19.5l-6-6";
  const POP_OUT_PATH = "M5 4.5h14a2.5 2.5 0 0 1 2.5 2.5v10a2.5 2.5 0 0 1-2.5 2.5H5A2.5 2.5 0 0 1 2.5 17V7A2.5 2.5 0 0 1 5 4.5zM13.2 12h4.6a1.2 1.2 0 0 1 1.2 1.2v2.6a1.2 1.2 0 0 1-1.2 1.2h-4.6a1.2 1.2 0 0 1-1.2-1.2v-2.6a1.2 1.2 0 0 1 1.2-1.2z";

  let host = null;
  let player = null;
  let popOut = null;
  let target = null;
  let fullscreenOwner = null;
  let hideTimer = 0;
  let shown = false;
  let following = 0;

  const isVideo = (node) => node instanceof HTMLVideoElement;
  const fullscreenNow = () => {
    const video = target || (fullscreenOwner && fullscreenOwner.deref());
    return !!(document.fullscreenElement || document.webkitFullscreenElement || (video && (video.webkitDisplayingFullscreen || video.webkitPresentationMode === "fullscreen")));
  };
  const pictureInPictureNow = () => !!(document.pictureInPictureElement || (target && target.webkitPresentationMode === "picture-in-picture"));
  const canPopOut = (video) => NATIVE_FLOAT || (document.pictureInPictureEnabled && typeof video.requestPictureInPicture === "function" && !video.disablePictureInPicture) || (typeof video.webkitSupportsPresentationMode === "function" && video.webkitSupportsPresentationMode("picture-in-picture"));
  const bigEnough = (rect) => rect.width >= NARROWEST && rect.height >= SHORTEST;
  const onScreen = (rect) => rect.bottom > 0 && rect.right > 0 && rect.top < window.innerHeight && rect.left < window.innerWidth;
  const hasPicture = (video) => video.videoWidth > 0 || video.readyState < 1;

  const glyph = (d) => {
    const icon = document.createElementNS(SVG, "svg");
    icon.setAttribute("viewBox", "0 0 24 24");
    const path = document.createElementNS(SVG, "path");
    path.setAttribute("d", d);
    icon.appendChild(path);
    return icon;
  };

  const control = (label, d, kind, action) => {
    const one = document.createElement("button");
    one.type = "button";
    one.className = kind;
    one.setAttribute("aria-label", label);
    one.appendChild(glyph(d));
    one.addEventListener("pointerdown", (event) => event.stopPropagation(), true);
    one.addEventListener("click", (event) => { event.preventDefault(); event.stopPropagation(); action(); }, true);
    return one;
  };

  const make = () => {
    host = document.createElement("ardia-video-button");
    host.inert = true;
    const root = host.attachShadow({ mode: "closed" });
    host.style.cssText = "all:initial !important;display:flex !important;gap:" + GAP + "px !important;position:fixed !important;left:0 !important;top:0 !important;z-index:2147483647 !important;transition:opacity .2s ease !important;opacity:0 !important;pointer-events:none !important";
    const style = document.createElement("style");
    style.textContent = `button{all:initial;box-sizing:border-box;width:${SIZE}px;height:${SIZE}px;border-radius:${SIZE / 2}px;display:flex;align-items:center;justify-content:center;cursor:pointer;-webkit-tap-highlight-color:transparent;box-shadow:0 2px 8px rgba(0,0,0,.3)}
.player{background:#6395fc}
.pop{background:rgba(28,28,30,.72)}
button:active{filter:brightness(.85)}
@media (prefers-color-scheme: dark){.player{background:#4a77d4}}
svg{width:20px;height:20px;fill:none;stroke:#fff;stroke-width:2.1;stroke-linecap:round;stroke-linejoin:round}`;
    root.appendChild(style);
    player = control("Open video player", EXPAND_PATH, "player", openPlayer);
    popOut = control("Pop out video", POP_OUT_PATH, "pop", popOutVideo);
    root.appendChild(player);
    root.appendChild(popOut);
  };

  const place = () => {
    following = 0;
    if (!shown) return;
    if (!target || !target.isConnected || fullscreenNow() || pictureInPictureNow()) { hide(); return; }
    const rect = target.getBoundingClientRect();
    if (!bigEnough(rect) || !onScreen(rect)) { hide(); return; }
    const width = popOut.style.display === "none" ? SIZE : SIZE * 2 + GAP;
    const left = Math.min(window.innerWidth - width - INSET, rect.right - width - INSET);
    const below = rect.bottom + INSET;
    const top = below + SIZE + INSET <= window.innerHeight ? below : rect.top - SIZE - INSET;
    if (top < INSET) { hide(); return; }
    host.style.setProperty("transform", `translate(${Math.round(Math.max(INSET, left))}px, ${Math.round(Math.max(INSET, top))}px)`, "important");
  };

  const follow = () => {
    if (!shown || following) return;
    following = requestAnimationFrame(place);
  };

  const show = (video) => {
    if (!isVideo(video) || !hasPicture(video)) return;
    if (fullscreenNow() || pictureInPictureNow()) return;
    const rect = video.getBoundingClientRect();
    if (!bigEnough(rect) || !onScreen(rect)) return;
    target = video;
    if (!host) make();
    popOut.style.display = canPopOut(video) ? "" : "none";
    if (!host.isConnected) (document.documentElement || document.body).appendChild(host);
    shown = true;
    place();
    if (!shown) return;
    host.inert = false;
    host.style.setProperty("opacity", "1", "important");
    host.style.setProperty("pointer-events", "auto", "important");
    clearTimeout(hideTimer);
    hideTimer = setTimeout(hide, SHOWN_MS);
  };

  const hide = () => {
    shown = false;
    target = null;
    clearTimeout(hideTimer);
    if (!host) return;
    host.inert = true;
    host.style.setProperty("opacity", "0", "important");
    host.style.setProperty("pointer-events", "none", "important");
  };

  const playIfPaused = (video) => {
    if (!video.paused) return;
    try { const started = video.play(); if (started && typeof started.catch === "function") started.catch(() => {}); } catch (_) {}
  };

  const goFullscreen = (video) => {
    try {
      if (document.fullscreenEnabled && typeof video.requestFullscreen === "function") {
        const asked = video.requestFullscreen();
        if (asked && typeof asked.catch === "function") asked.catch(() => { if (typeof video.webkitEnterFullscreen === "function") video.webkitEnterFullscreen(); });
      } else if (typeof video.webkitEnterFullscreen === "function") {
        video.webkitEnterFullscreen();
      }
    } catch (_) {}
  };

  const openPlayer = () => {
    const video = target;
    hide();
    if (!video || !video.isConnected) return;
    playIfPaused(video);
    clearPlayer();
    fullscreenOwner = new WeakRef(video);
    try { video[PLAYER] = true; video[POP_OUT] = false; } catch (_) {}
    goFullscreen(video);
  };

  const popOutVideo = () => {
    const video = target;
    hide();
    if (!video || !video.isConnected) return;
    playIfPaused(video);
    if (NATIVE_FLOAT) {
      clearPlayer();
      fullscreenOwner = new WeakRef(video);
      try { video[POP_OUT] = true; video[PLAYER] = false; } catch (_) {}
      goFullscreen(video);
      return;
    }
    try {
      if (typeof video.webkitSetPresentationMode === "function" && video.webkitSupportsPresentationMode("picture-in-picture")) video.webkitSetPresentationMode("picture-in-picture");
      else if (typeof video.requestPictureInPicture === "function") video.requestPictureInPicture().catch(() => {});
    } catch (_) {}
  };

  const clearPlayer = () => {
    const video = fullscreenOwner && fullscreenOwner.deref();
    fullscreenOwner = null;
    if (video) { try { video[PLAYER] = false; video[POP_OUT] = false; } catch (_) {} }
  };

  const leftPlayer = () => {
    if (fullscreenNow()) { hide(); return; }
    clearPlayer();
  };

  const videoAt = (x, y) => {
    const candidates = target && target.isConnected ? [target, ...document.querySelectorAll("video")] : document.querySelectorAll("video");
    for (const video of candidates) {
      if (!isVideo(video)) continue;
      const rect = video.getBoundingClientRect();
      if (x >= rect.left && x <= rect.right && y >= rect.top && y <= rect.bottom && (!video.paused || video.currentTime > 0)) return video;
    }
    return null;
  };

  new MutationObserver(() => { if (target && !target.isConnected) hide(); }).observe(document, { childList: true, subtree: true });
  window.addEventListener("pagehide", hide, true);
  window.addEventListener("playing", (event) => show(event.target), true);
  window.addEventListener("pointerdown", (event) => {
    if (host && event.composedPath && event.composedPath().includes(host)) return;
    const video = videoAt(event.clientX, event.clientY);
    if (video) show(video);
  }, { capture: true, passive: true });
  window.addEventListener("scroll", follow, { capture: true, passive: true });
  window.addEventListener("resize", follow, { passive: true });
  document.addEventListener("fullscreenchange", leftPlayer, true);
  document.addEventListener("webkitfullscreenchange", leftPlayer, true);
  window.addEventListener("webkitbeginfullscreen", hide, true);
  window.addEventListener("webkitendfullscreen", leftPlayer, true);
  window.addEventListener("emptied", (event) => { if (event.target === target) hide(); }, true);
})();
