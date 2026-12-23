export {};

type Outbound =
  | { type: "ardia-demo:ready"; sidebarAddress: boolean }
  | { type: "ardia-demo:engaged" }
  | { type: "ardia-demo:error"; message?: string };

const DESKTOP_LOGICAL_WIDTH = 1360;
const PHONE_LOGICAL_WIDTH = 640;
const PHONE_BOX_WIDTH = 400;
const DESKTOP_BOX_WIDTH = 860;
const FAR_SCREENS = 1;
const DEFER_SCROLL_PX = 40;
const DEFER_PRELOAD_MARGIN = "300px 0px";
const SCROLL_IDLE_MS = 220;
const HERO_WAIT_MS = 1200;
const WARM_IDLE_MS = 1500;
const MODIFIER_KEYS = ["Meta", "Control", "Alt", "Shift", "CapsLock"];

const root = document.querySelector<HTMLElement>("[data-demo]");
const stage = root?.querySelector<HTMLElement>("[data-demo-stage]");
const frame = stage?.querySelector<HTMLIFrameElement>(".demo-frame");
const poster = root?.querySelector<HTMLElement>("[data-demo-poster]");
const controls = document.querySelector<HTMLElement>("[data-demo-controls]");

function minLogicalWidth(boxWidth: number) {
  const t = Math.min(1, Math.max(0, (boxWidth - PHONE_BOX_WIDTH) / (DESKTOP_BOX_WIDTH - PHONE_BOX_WIDTH)));
  return PHONE_LOGICAL_WIDTH + t * (DESKTOP_LOGICAL_WIDTH - PHONE_LOGICAL_WIDTH);
}

function fit(frameEl: HTMLIFrameElement, box: HTMLElement) {
  const size = getComputedStyle(box);
  const width = parseFloat(size.width);
  const height = parseFloat(size.height);
  if (!width || !height) return;
  const logicalWidth = Math.max(width, minLogicalWidth(width));
  const scale = width / logicalWidth;
  frameEl.style.width = `${logicalWidth}px`;
  frameEl.style.height = `${height / scale}px`;
  frameEl.style.transform = `scale(${scale})`;
  box.style.setProperty("--demo-scale", String(scale));
}

function restWhileFar(box: HTMLElement) {
  const observer = new IntersectionObserver(
    (entries) => {
      const entry = entries[entries.length - 1];
      if (!entry) return;
      if (entry.isIntersecting) delete box.dataset.far;
      else box.dataset.far = "";
    },
    { rootMargin: `${FAR_SCREENS * 100}% 0px` },
  );
  observer.observe(box);
}

async function warmCache(src: string) {
  const connection = (navigator as Navigator & { connection?: { saveData?: boolean; effectiveType?: string } }).connection;
  if (document.documentElement.dataset.device === "phone" || connection?.saveData || (connection?.effectiveType ?? "4g") !== "4g") return;
  const page = new URL(src, location.href);
  const html = await fetch(page, { priority: "low" }).then((response) => response.text());
  const files = new Set([...html.matchAll(/"(\.\/[\w./-]+\.(?:js|wasm))"/g)].map(([, file]) => file!));
  await Promise.all(
    [...files].map(async (file) => {
      const response = await fetch(new URL(file, page), { priority: "low" });
      await response.body?.pipeTo(new WritableStream());
    }),
  );
}

function whenHeroSettles(run: () => void) {
  const hero = document.querySelector<HTMLElement>("[data-meadow]");
  const settled = () => !hero || hero.dataset.meadow === "ready" || hero.dataset.meadow === "failed";
  const idle = () => ("requestIdleCallback" in window ? requestIdleCallback(run, { timeout: WARM_IDLE_MS }) : setTimeout(run, WARM_IDLE_MS));
  if (settled()) {
    idle();
    return;
  }
  const observer = new MutationObserver(() => {
    if (!settled()) return;
    observer.disconnect();
    idle();
  });
  observer.observe(hero!, { attributes: true, attributeFilter: ["data-meadow"] });
}

function deferFrame(rootEl: HTMLElement, frameEl: HTMLIFrameElement, deferredSrc: string, onLoad: () => void) {
  let started = false;
  let inView = false;
  let visibleObserver: IntersectionObserver | null = null;
  let heroObserver: MutationObserver | null = null;
  let heroTimer = 0;
  let scrollIdleTimer = 0;
  let lastScrollAt = 0;

  const cleanup = () => {
    visibleObserver?.disconnect();
    heroObserver?.disconnect();
    clearTimeout(heroTimer);
    clearTimeout(scrollIdleTimer);
    removeEventListener("scroll", onScroll);
    document.removeEventListener("click", onNavClick, true);
    poster?.removeEventListener("pointerdown", loadNow);
    poster?.removeEventListener("pointerenter", onPointerEnter);
  };

  const loadNow = () => {
    if (started) return;
    started = true;
    cleanup();
    delete frameEl.dataset.src;
    frameEl.addEventListener("load", onLoad, { once: true });
    frameEl.src = deferredSrc;
  };

  const isScrolling = () => lastScrollAt > 0 && performance.now() - lastScrollAt < SCROLL_IDLE_MS;

  const scheduleWhenIdle = () => {
    if (started || !inView) return;
    const elapsed = lastScrollAt > 0 ? performance.now() - lastScrollAt : SCROLL_IDLE_MS;
    clearTimeout(scrollIdleTimer);
    if (elapsed >= SCROLL_IDLE_MS) {
      loadAfterHero();
      return;
    }
    scrollIdleTimer = window.setTimeout(() => {
      scrollIdleTimer = 0;
      if (inView) loadAfterHero();
    }, SCROLL_IDLE_MS - elapsed);
  };

  const loadAfterHero = () => {
    if (started || !inView) return;
    const hero = document.querySelector<HTMLElement>("[data-meadow]");
    if (!hero || hero.dataset.meadow === "ready" || hero.dataset.meadow === "failed" || window.scrollY >= DEFER_SCROLL_PX) {
      loadNow();
      return;
    }
    if (heroObserver) return;
    heroObserver = new MutationObserver(() => {
      if (hero.dataset.meadow === "ready" || hero.dataset.meadow === "failed") scheduleWhenIdle();
    });
    heroObserver.observe(hero, { attributes: true, attributeFilter: ["data-meadow"] });
    heroTimer = window.setTimeout(scheduleWhenIdle, HERO_WAIT_MS);
  };

  const onScroll = () => {
    if (document.documentElement.hasAttribute("data-takeover")) {
      if (inView && window.scrollY > 0 && rootEl.getBoundingClientRect().bottom > 0) loadNow();
      return;
    }
    lastScrollAt = performance.now();
    if (started) return;
    clearTimeout(scrollIdleTimer);
    if (inView) {
      scrollIdleTimer = window.setTimeout(() => {
        scrollIdleTimer = 0;
        if (inView) loadAfterHero();
      }, SCROLL_IDLE_MS);
    }
  };

  const onNavClick = (event: MouseEvent) => {
    const link = (event.target as Element | null)?.closest<HTMLAnchorElement>('a[href$="#demo"], a[data-section="demo"]');
    if (link) loadNow();
  };

  const onPointerEnter = () => {
    if (started) return;
    if (isScrolling()) {
      scheduleWhenIdle();
      return;
    }
    loadNow();
  };

  visibleObserver = new IntersectionObserver(
    (entries) => {
      inView = entries[entries.length - 1]?.isIntersecting ?? false;
      if (document.documentElement.hasAttribute("data-takeover") && window.scrollY === 0) return;
      if (inView) scheduleWhenIdle();
      else clearTimeout(scrollIdleTimer);
    },
    { rootMargin: DEFER_PRELOAD_MARGIN },
  );
  visibleObserver.observe(rootEl);

  addEventListener("scroll", onScroll, { passive: true });
  document.addEventListener("click", onNavClick, { capture: true, passive: true });
  poster?.addEventListener("pointerdown", loadNow, { passive: true });
  poster?.addEventListener("pointerenter", onPointerEnter, { passive: true });
  if (location.hash === "#demo") loadNow();
  whenHeroSettles(() => {
    if (!started) warmCache(deferredSrc).catch(() => {});
  });
}

function start(rootEl: HTMLElement, box: HTMLElement, frameEl: HTMLIFrameElement) {
  fit(frameEl, box);
  new ResizeObserver(() => fit(frameEl, box)).observe(box);
  restWhileFar(box);

  const watchForFirstUse = (view: Window) => {
    const markTried = (event: Event) => {
      if (MODIFIER_KEYS.includes((event as KeyboardEvent).key)) return;
      rootEl.setAttribute("data-tried", "");
      for (const type of ["pointerup", "keydown"]) view.removeEventListener(type, markTried, true);
    };
    for (const type of ["pointerup", "keydown"]) view.addEventListener(type, markTried, true);
  };

  const goLive = (sidebarAddress: boolean) => {
    if (rootEl.dataset.live === "") return;
    if (frameEl.contentWindow) watchForFirstUse(frameEl.contentWindow);
    rootEl.toggleAttribute("data-toolbar", !sidebarAddress);
    rootEl.dataset.live = "";
    poster?.setAttribute("inert", "");
    box.removeAttribute("inert");
    if (controls) controls.hidden = false;
  };

  addEventListener("message", (event: MessageEvent<Outbound>) => {
    if (event.source !== frameEl.contentWindow || event.origin !== location.origin || !event.data || typeof event.data !== "object") return;
    if (event.data.type === "ardia-demo:ready") goLive(event.data.sidebarAddress);
    if (event.data.type === "ardia-demo:engaged") {
      rootEl.setAttribute("data-engaged", "");
      rootEl.dataset.hint = "Try Split View.";
    }
  });

  const sayHello = () => frameEl.contentWindow?.postMessage({ type: "ardia-demo:hello" }, location.origin);
  const deferredSrc = frameEl.dataset.src;
  if (deferredSrc && !frameEl.getAttribute("src")) {
    deferFrame(rootEl, frameEl, deferredSrc, sayHello);
  } else {
    frameEl.addEventListener("load", sayHello, { once: true });
    sayHello();
  }
}

if (root && stage && frame) start(root, stage, frame);
