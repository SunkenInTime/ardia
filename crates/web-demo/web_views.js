const views = new Map();
const streams = new Map();
const streamed = new Set(["x", "youtube", "instagram", "maps", "airbnb", "tmdb", "spotify", "hackernews", "github", "mdn", "webgpu"]);
const welcome = /(^|\.)(wikipedia\.org|wikivoyage\.org|excalidraw\.com|tldraw\.com|caniuse\.com|typescriptlang\.org|tailwindcss\.com|astro\.build|react\.dev|vite\.dev|rust-lang\.org|threejs\.org|openstreetmap\.org|bing\.com)$/;

function address({ key, url }) {
  if (key === "ardia") return "./ardia/";
  if (key !== "web") return url;
  const page = new URL(url);
  if (/^www\.google\.[a-z.]+$|^google\.[a-z.]+$/.test(page.hostname) && page.pathname === "/search") {
    page.searchParams.set("igu", "1");
    return page.href;
  }
  const video = page.hostname === "youtu.be" ? page.pathname.slice(1) : /(^|\.)youtube\.com$/.test(page.hostname) && page.searchParams.get("v");
  if (video) return `https://www.youtube.com/embed/${encodeURIComponent(video)}`;
  if (/^(ardia\.dev|www\.ardia\.dev)$/.test(page.hostname)) return "./ardia/";
  return welcome.test(page.hostname) ? url : null;
}

document.head.append(Object.assign(document.createElement("style"), {
  textContent: "[data-page]{position:absolute;z-index:1;overflow:hidden}[data-page][hidden]{display:block;visibility:hidden;z-index:0;pointer-events:none}[data-page]>:first-child{display:block;position:absolute;border:0}",
}));

function createView(page) {
  const embedded = !streamed.has(page.key);
  const view = document.createElement("div");
  const inner = document.createElement(embedded ? "iframe" : "div");
  view.dataset.page = page.key;
  view.dataset.url = page.url;
  if (embedded) {
    inner.title = page.title;
    inner.referrerPolicy = "strict-origin-when-cross-origin";
    inner.sandbox = "allow-scripts allow-same-origin allow-forms allow-popups allow-popups-to-escape-sandbox allow-presentation";
    inner.src = address(page);
    const search = page.key === "web" && new URL(page.url).searchParams.get("q");
    if (search) setTimeout(() => name_page(page.id, `${search} - Google Search`));
  } else {
    inner.style.background = "#f7f8fb";
    inner.setAttribute("aria-label", page.title);
  }
  view.append(inner);
  frame.append(view);
  views.set(page.id, view);
  if (!embedded) streams.set(page.id, connectPage(inner, page.key, page.url));
  return view;
}

const contains = (outer, inner) => outer.x <= inner.x && outer.y <= inner.y &&
  outer.x + outer.width >= inner.x + inner.width && outer.y + outer.height >= inner.y + inner.height;

function openings(page, scale) {
  return page.masks
    .filter((mask, i, all) => !all.some((other, j) => j !== i && contains(other, mask) && (j < i || !contains(mask, other))))
    .map(({ x, y, width, height, radius = 12 * scale }) => ({
      x: x / scale, y: y / scale, width: width / scale, height: height / scale,
      radius: Math.min(radius, width / 2, height / 2) / scale,
    }));
}

function cutout(area, holes) {
  if (!holes.length) return "none";
  let clip = `M0 0H${area.width}V${area.height}H0Z`;
  for (const { radius: r, ...hole } of holes) {
    const w = hole.width - 2 * r;
    const h = hole.height - 2 * r;
    clip += `M${hole.x - area.x + r} ${hole.y - area.y}h${w}a${r} ${r} 0 0 1 ${r} ${r}v${h}a${r} ${r} 0 0 1 ${-r} ${r}h${-w}a${r} ${r} 0 0 1 ${-r} ${-r}v${-h}a${r} ${r} 0 0 1 ${r} ${-r}z`;
  }
  return `path(evenodd, "${clip}")`;
}

const place = (element, { x, y, width, height }) =>
  Object.assign(element.style, { left: x + "px", top: y + "px", width: width + "px", height: height + "px" });

const lifted = document.createElement("div");
lifted.dataset.card = "";
lifted.hidden = true;
lifted.style.cssText = "position:absolute;z-index:2;pointer-events:none;border-radius:8px;box-shadow:0 6px 16px rgb(0 0 0 / 0.35),0 0 0 0.5px rgb(0 0 0 / 0.12)";
frame.append(lifted);

const logical = ({ x, y, width, height }, scale) => ({ x: x / scale, y: y / scale, width: width / scale, height: height / scale });

const meets = (a, b) => a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height;

const apart = holes => holes.filter((hole, i) =>
  !holes.some((other, j) => j !== i && meets(hole, other) && other.width * other.height > hole.width * hole.height));

function placeView(view, page, scale, dropping) {
  const area = logical(page.frame, scale);
  const whole = page.viewport ? logical(page.viewport, scale) : area;
  place(view, area);
  place(view.firstChild, { ...whole, x: whole.x - area.x, y: whole.y - area.y });
  view.style.borderRadius = area.y > 32 ? "0 0 8px 8px" : "8px";
  const holes = openings(page, scale);
  view.style.clipPath = cutout(area, dropping ? apart(holes) : holes);
}

const dropArea = document.createElement("div");
dropArea.dataset.drop = "";
dropArea.hidden = true;
dropArea.style.cssText = "position:absolute;z-index:2;box-sizing:border-box;pointer-events:none;border:1.5px solid rgb(255 255 255 / 0.92);border-radius:16px;background:rgb(15 16 23 / 0.71)";
frame.append(dropArea);

function placeDrop(drop, pages, scale) {
  dropArea.hidden = !drop;
  if (!drop) return;
  place(dropArea, drop);
  dropArea.style.opacity = drop.opacity;
  dropArea.style.clipPath = cutout(drop, apart(pages.flatMap(page => openings(page, scale))));
}

const idle = window.requestIdleCallback ?? (run => setTimeout(run, 200));
const saving = navigator.connection?.saveData;
const narrow = matchMedia("(max-width: 700px)").matches;
let resting;
let warming = false;

window.ardiaWarmPages = () => {
  const { story } = JSON.parse(lastLayout ?? "{}");
  if (story) warm(story.ready);
};

function warm(ready) {
  if (warming || saving || !reportedReady || !resting) return;
  const next = ready.find(page => !views.has(page.id) && (!narrow || page.key === "guide" || page.key === "map"));
  if (!next) return;
  warming = true;
  idle(() => {
    if (!views.has(next.id)) {
      const view = createView(next);
      view.hidden = true;
      place(view, resting);
      place(view.firstChild, { ...resting, x: 0, y: 0 });
      view.firstChild.addEventListener("load", () => {
        warming = false;
        warm(ready);
      }, { once: true });
    } else {
      warming = false;
    }
  });
}

let lastLayout;
const hostDemo = sidebarAddress && window.frameElement?.closest("[data-demo]");

window.ardiaMountPages = layout => {
  if (layout === lastLayout) return;
  lastLayout = layout;
  const { pages: shown, scale, open, sidebar, drop, card, story } = JSON.parse(layout);
  const pages = shown.filter(page => address(page));
  placeDrop(drop, pages, scale);
  lifted.hidden = !card;
  if (card) place(lifted, card);
  const single = pages.length === 1 ? pages[0] : null;
  if (single) resting = logical(single.frame, scale);
  const useHero = hostDemo && !document.fullscreenElement &&
    hostDemo.ownerDocument.documentElement.hasAttribute("data-takeover") &&
    single?.key === "ardia" &&
    Math.abs(single.frame.y - 9 * scale) < 1 && Math.abs(single.frame.x + single.frame.width - (innerWidth - 9) * scale) < 2;
  if (hostDemo) {
    hostDemo.toggleAttribute("data-host-hero", useHero);
    hostDemo.dispatchEvent(new CustomEvent("ardia-demo:page", { detail: {
      left: pages.length ? Math.min(...pages.map(page => page.frame.x)) / scale : Math.max(9, sidebar),
      openings: useHero ? openings(single, scale) : [],
      covered: !card && !drop && pages.some(page => page.masks.length),
      closed: shown.length > pages.length,
      size: [innerWidth, innerHeight],
      story,
    } }));
  }
  for (const [id, view] of views) {
    const current = pages.find(page => page.id === id);
    if (!open.includes(id) || (current && (useHero || current.url !== view.dataset.url))) {
      streams.get(id)?.();
      streams.delete(id);
      view.remove();
      views.delete(id);
    } else {
      view.hidden = !current;
      if (streams.has(id)) view.firstChild.hidden = !current;
    }
  }
  if (story) warm(story.ready);
  if (useHero) return;
  for (const page of pages) {
    const view = views.get(page.id) ?? createView(page);
    placeView(view, page, scale, drop || card);
  }
};

if (hostDemo) {
  const syncHero = () => {
    if (!lastLayout) return;
    const layout = lastLayout;
    lastLayout = undefined;
    window.ardiaMountPages(layout);
  };
  const observer = new MutationObserver(syncHero);
  observer.observe(hostDemo.ownerDocument.documentElement, { attributeFilter: ["data-takeover"] });
  document.addEventListener("fullscreenchange", syncHero);
  window.addEventListener("pagehide", event => {
    if (!event.persisted) observer.disconnect();
  });
}

const SWIPE = { began: 1, moved: 2, ended: 3, gliding: 4, settled: 5 };
const swipe = { stage: "rest", timer: 0, recent: [], at: null };

function finishSwipe() {
  clearTimeout(swipe.timer);
  if (swipe.stage === "rest") return;
  const phase = swipe.stage === "gliding" ? SWIPE.settled : SWIPE.ended;
  swipe.stage = "rest";
  swipe.recent = [];
  const event = new WheelEvent("wheel", { ...swipe.at, deltaX: 0, deltaY: 0, bubbles: true, cancelable: true });
  event.ardiaPhase = phase;
  frame.querySelector("canvas")?.dispatchEvent(event);
}

const coasting = recent => recent.length >= 6 &&
  recent.slice(-6).every((size, i, last) => !i || size <= last[i - 1]) && recent.at(-1) < recent.at(-6) * 0.88;

function phaseOf(event) {
  const size = Math.hypot(event.deltaX, event.deltaY);
  if (swipe.stage === "rest") {
    swipe.recent = [size];
    swipe.stage = "moving";
    return SWIPE.began;
  }
  const last = swipe.recent.at(-1);
  swipe.recent.push(size);
  if (swipe.recent.length > 12) swipe.recent.shift();
  if (swipe.stage === "moving") {
    if (!coasting(swipe.recent)) return SWIPE.moved;
    swipe.stage = "gliding";
    return SWIPE.ended;
  }
  if (size > last * 1.4 + 3) {
    swipe.recent = [size];
    swipe.stage = "moving";
    return SWIPE.began;
  }
  return SWIPE.gliding;
}

const notched = event => event.deltaMode !== 0 ||
  (event.wheelDeltaX % 120 === 0 && event.wheelDeltaY % 120 === 0 && Math.abs(event.deltaX) + Math.abs(event.deltaY) >= 50);

window.addEventListener("wheel", event => {
  if (event.ardiaPhase || event.ctrlKey || !(event.target instanceof HTMLCanvasElement) || event.target.parentElement !== frame || notched(event)) return;
  if (swipe.stage === "rest" && Math.abs(event.deltaY) >= Math.abs(event.deltaX)) return;
  event.ardiaPhase = phaseOf(event);
  swipe.at = { clientX: event.clientX, clientY: event.clientY };
  clearTimeout(swipe.timer);
  swipe.timer = setTimeout(finishSwipe, 140);
}, { capture: true, passive: true });

const ROW = 34;
const HOLD = 260;
const LIFT = 8;
const finger = { id: null, start: null, at: null, lifted: false, timer: 0 };

function rowUnder({ x, y }) {
  const { story, sidebar } = JSON.parse(lastLayout ?? "{}");
  return Boolean(story?.sidebar) && x < sidebar &&
    [...story.tabs, ...story.splits].some(({ top }) => top !== null && y >= top && y < top + ROW);
}

function asMouse(type, { x, y }) {
  const pressed = type === "pointerdown" || (type === "pointermove" && finger.lifted);
  frame.querySelector("canvas")?.dispatchEvent(new PointerEvent(type, {
    view: window, bubbles: true, cancelable: true, composed: true, pointerId: 1, pointerType: "mouse", isPrimary: true,
    clientX: x, clientY: y, button: type === "pointermove" ? -1 : 0, buttons: pressed ? 1 : 0,
  }));
}

function lift() {
  clearTimeout(finger.timer);
  const { id } = finger;
  finger.id = null;
  frame.querySelector("canvas")?.dispatchEvent(new PointerEvent("pointercancel", {
    bubbles: true, pointerId: id, pointerType: "touch", isPrimary: true, clientX: finger.at.x, clientY: finger.at.y,
  }));
  asMouse("pointermove", finger.start);
  asMouse("pointerdown", finger.start);
  finger.id = id;
  finger.lifted = true;
  asMouse("pointermove", { x: finger.at.x + LIFT, y: finger.at.y });
}

function letGo() {
  const field = document.querySelector("textarea");
  for (const type of ["keydown", "keyup"]) {
    field?.dispatchEvent(new KeyboardEvent(type, { key: "Escape", code: "Escape", bubbles: true, cancelable: true }));
  }
}

function followFinger(event) {
  if (event.pointerType !== "touch" || !(event.target instanceof HTMLCanvasElement) || event.target.parentElement !== frame) return;
  const at = { x: event.clientX, y: event.clientY };
  if (event.type === "pointerdown") {
    if (finger.id !== null || !event.isPrimary || !rowUnder(at)) return;
    Object.assign(finger, { id: event.pointerId, start: at, at, lifted: false, timer: setTimeout(lift, HOLD) });
    return;
  }
  if (event.pointerId !== finger.id) return;
  finger.at = at;
  if (event.type === "pointermove" && !finger.lifted) {
    const across = at.x - finger.start.x;
    const down = Math.abs(at.y - finger.start.y);
    if (Math.hypot(across, down) < 8) return;
    if (across > down * 0.5) lift();
    else {
      clearTimeout(finger.timer);
      finger.id = null;
    }
    return;
  }
  const { lifted } = finger;
  if (event.type !== "pointermove") {
    clearTimeout(finger.timer);
    finger.id = null;
    finger.lifted = false;
  }
  if (!lifted) return;
  event.stopImmediatePropagation();
  if (event.type === "pointercancel") letGo();
  asMouse(event.type, at);
}

for (const type of ["pointerdown", "pointermove", "pointerup", "pointercancel"]) window.addEventListener(type, followFinger, { capture: true });
frame.addEventListener("touchmove", event => {
  if (finger.lifted && event.cancelable) event.preventDefault();
}, { passive: false });

window.ardiaShowChange = show_change;
window.ardiaRestartStory = restart_story;
