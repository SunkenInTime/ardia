#ifndef ARDIA_WIN_PAGE_THEME_SCRIPT_H_
#define ARDIA_WIN_PAGE_THEME_SCRIPT_H_

namespace ardia_win {

inline constexpr char kThemeScript[] = R"JS((() => {
  if (globalThis.ardiaTheme || window !== window.top || !/^(https?|file):$/.test(location.protocol)) return;
  const api = (globalThis.ardiaTheme = {});
  const send = (kind, data) => {
    try {
      globalThis.ardiaPeekSend(JSON.stringify({ kind, data }));
    } catch (e) {}
  };
  const guard = (fn) => (...args) => {
    try {
      return fn(...args);
    } catch (e) {}
  };
  const srgbFromLinear = (v) => (v <= 0.0031308 ? 12.92 * v : 1.055 * v ** (1 / 2.4) - 0.055);
  const linearFromSrgb = (v) => {
    const magnitude = Math.abs(v);
    return Math.sign(v) * (magnitude <= 0.04045 ? magnitude / 12.92 : ((magnitude + 0.055) / 1.055) ** 2.4);
  };
  const multiply = (matrix, [x, y, z]) => matrix.map(([a, b, c]) => a * x + b * y + c * z);
  const XYZ_D65_TO_LINEAR_SRGB = [
    [3.2409699419045226, -1.537383177570094, -0.4986107602930034],
    [-0.9692436362808796, 1.8759675015077202, 0.04155505740717559],
    [0.05563007969699366, -0.20397695888897652, 1.0569715142428786],
  ];
  const XYZ_D50_TO_D65 = [
    [0.955473421488075, -0.02309845494876471, 0.06325924320057072],
    [-0.0283697093338637, 1.0099953980813041, 0.021041441191917323],
    [0.012314014864481998, -0.020507649298898964, 1.330365926242124],
  ];
  const LINEAR_P3_TO_XYZ_D65 = [
    [0.4865709486482162, 0.26566769316909306, 0.1982172852343625],
    [0.2289745640697488, 0.6917385218365064, 0.079286914093745],
    [0, 0.04511338185890264, 1.043944368900976],
  ];
  const D50_WHITE = [0.3457 / 0.3585, 1, (1 - 0.3457 - 0.3585) / 0.3585];
  const LAB_EPSILON = 216 / 24389;
  const LAB_KAPPA = 24389 / 27;
  const labToLinearSrgb = ([l, a, b]) => {
    const fy = (l + 16) / 116;
    const fx = fy + a / 500;
    const fz = fy - b / 200;
    const xyzD50 = [
      fx ** 3 > LAB_EPSILON ? fx ** 3 : (116 * fx - 16) / LAB_KAPPA,
      l > LAB_KAPPA * LAB_EPSILON ? fy ** 3 : l / LAB_KAPPA,
      fz ** 3 > LAB_EPSILON ? fz ** 3 : (116 * fz - 16) / LAB_KAPPA,
    ].map((v, i) => v * D50_WHITE[i]);
    return multiply(XYZ_D65_TO_LINEAR_SRGB, multiply(XYZ_D50_TO_D65, xyzD50));
  };
  const oklabToLinearSrgb = ([l, a, b]) => {
    const lms = [
      l + 0.3963377774 * a + 0.2158037573 * b,
      l - 0.1055613458 * a - 0.0638541728 * b,
      l - 0.0894841775 * a - 1.291485548 * b,
    ].map((v) => v ** 3);
    return multiply(
      [
        [4.0767416621, -3.3077115913, 0.2309699292],
        [-1.2684380046, 2.6097574011, -0.3413193965],
        [-0.0041960863, -0.7034186147, 1.707614701],
      ],
      lms,
    );
  };
  const fromPolar = ([l, chroma, hue]) => [l, chroma * Math.cos((hue * Math.PI) / 180), chroma * Math.sin((hue * Math.PI) / 180)];
  const LINEAR_SRGB_FROM = {
    srgb: (channels) => channels.slice(0, 3).map(linearFromSrgb),
    "srgb-linear": (channels) => channels.slice(0, 3),
    "display-p3": (channels) => multiply(XYZ_D65_TO_LINEAR_SRGB, multiply(LINEAR_P3_TO_XYZ_D65, channels.slice(0, 3).map(linearFromSrgb))),
    lab: labToLinearSrgb,
    lch: (channels) => labToLinearSrgb(fromPolar(channels)),
    oklab: oklabToLinearSrgb,
    oklch: (channels) => oklabToLinearSrgb(fromPolar(channels)),
  };
  const parse = (css) => {
    if (!css) return null;
    if (/^rgba?\(/.test(css)) {
      const m = css.match(/[\d.]+/g);
      if (!m || m.length < 3) return null;
      return { r: +m[0], g: +m[1], b: +m[2], a: m[3] === undefined ? 1 : +m[3] };
    }
    const m = css.match(/^(?:color\(([\w-]+)|(lab|lch|oklab|oklch)\()\s*([^/)]*?)\s*(?:\/\s*([\d.]+%?)\s*)?\)$/);
    const toLinearSrgb = m && LINEAR_SRGB_FROM[m[1] ?? m[2]];
    if (!toLinearSrgb) return null;
    const channels = m[3].split(/\s+/).map((token) => (token === "none" ? 0 : parseFloat(token)));
    if (channels.length < 3 || channels.some((n) => !Number.isFinite(n))) return null;
    const [r, g, b] = toLinearSrgb(channels).map((v) => Math.min(255, Math.max(0, srgbFromLinear(v) * 255)));
    const alpha = m[4] === undefined ? 1 : parseFloat(m[4]) / (m[4].endsWith("%") ? 100 : 1);
    return { r, g, b, a: Math.min(1, Math.max(0, alpha)) };
  };
  const hex = (c) => "#" + [c.r, c.g, c.b].map((n) => Math.round(n).toString(16).padStart(2, "0")).join("").toUpperCase();
  const apply = Reflect.apply;
  const nativeAddListener = EventTarget.prototype.addEventListener;
  const raf = window.requestAnimationFrame;
  const clock = window.performance;
  const onReady = (fn) =>
    document.readyState === "loading" ? document.addEventListener("DOMContentLoaded", fn, { once: true }) : fn();
  const setTimer = window.setTimeout;
  const clearTimer = window.clearTimeout;
  const NativeMutationObserver = window.MutationObserver;
  const after = (fn, ms) => apply(setTimer, window, [fn, ms]);
  const nextFrame = (fn) => apply(raf, window, [fn]);
  const idleCallback = window.requestIdleCallback;
  const THEME_IDLE_WAIT_MS = 1000;
  const whenIdle = (fn) =>
    typeof idleCallback === "function" ? apply(idleCallback, window, [fn, { timeout: THEME_IDLE_WAIT_MS }]) : fn();
  const pageBackground = (styleOf) => {
    for (const el of [document.body, document.documentElement]) {
      const c = parse(styleOf(el).backgroundColor);
      if (c && c.a > 0) return c;
    }
    const dark = /dark/.test(styleOf(document.documentElement).colorScheme) && matchMedia("(prefers-color-scheme: dark)").matches;
    return dark ? { r: 18, g: 18, b: 18, a: 1 } : { r: 255, g: 255, b: 255, a: 1 };
  };
  const blend = (c, under) =>
    c.a >= 1 ? c : { r: c.r * c.a + under.r * (1 - c.a), g: c.g * c.a + under.g * (1 - c.a), b: c.b * c.a + under.b * (1 - c.a), a: 1 };
  const BAND_PROBE_Y = 1;
  const BAND_MIN_DEVICE_HEIGHT = 11;
  const BAND_EDGE_SLOP = 1;
  const BAND_SAMPLE_GAP_MS = 100;
  const BAND_TRANSITION_MISS_GAP_MS = 250;
  const NON_BAND_SCROLLER_TTL_MS = 5000;
  const OFF_BAND_RESAMPLE_GAP_MS = 1000;
  const PICTURE_ELEMENTS = new Set(["img", "video", "picture"]);
  const BAND_TRANSITION_PROPERTIES = new Set([
    "background-color",
    "opacity",
    "visibility",
    "transform",
    "translate",
    "top",
    "height",
    "width",
    "background-position",
    "background-position-x",
    "background-position-y",
    "background-size",
    "object-position",
  ]);
  const bandWidth = () => (document.documentElement && document.documentElement.clientWidth) || innerWidth;
  const isBand = (box, width) =>
    box.height * (window.devicePixelRatio || 1) >= BAND_MIN_DEVICE_HEIGHT &&
    box.width >= width / 3 &&
    (box.left <= BAND_EDGE_SLOP || box.right >= width - BAND_EDGE_SLOP);
  const isPinned = (el, styleOf) => {
    for (let node = el; node && node !== document.body && node !== document.documentElement; node = node.parentElement) {
      const position = styleOf(node).position;
      if (position === "fixed" || position === "sticky") return true;
    }
    return false;
  };
  const shownOpacity = (el, opacity, styleOf) => {
    for (let node = el.parentElement; node; node = node.parentElement) {
      opacity *= +styleOf(node).opacity;
      if (opacity === 0) return 0;
    }
    return opacity;
  };
  let nonBandScrollers = new WeakMap();
  let bandScrollers = new WeakSet();
  let sampledBandElements = new Set();
  const boxOf = ({ left, top, width, height }) => [left, top, width, height].map((n) => Math.round(n)).join(" ");
  const oncePerElement = (read) => {
    const values = new Map();
    return (el) => {
      if (!values.has(el)) values.set(el, read(el));
      return values.get(el);
    };
  };
  const rootPicture = (styleOf) => {
    for (const root of [document.body, document.documentElement]) {
      const style = styleOf(root);
      if (parse(style.backgroundColor)?.a > 0) break;
      if (style.backgroundImage && style.backgroundImage !== "none") {
        return [style.backgroundImage, style.backgroundPosition, style.backgroundSize, boxOf(root.getBoundingClientRect()), innerHeight].join("|");
      }
    }
    return "";
  };
  const bandAt = (x, band) => {
    const { page, pinnedOnly, sampled, styleOf, layerOf } = band;
    const layers = [];
    let translucentPinned = false;
    let underPicture = "";
    for (const el of document.elementsFromPoint(x, BAND_PROBE_Y)) {
      if (el === document.body || el === document.documentElement) {
        if (!layers.length) {
          band.rootPicture ??= rootPicture(styleOf);
          underPicture = band.rootPicture;
        }
        break;
      }
      const layer = layerOf(el);
      if (!layer) continue;
      if (layer.picture) {
        if (!layers.length && layer.pictureKey === undefined) {
          const { replaced, cs, box } = layer;
          const source = (replaced && (el.currentSrc || el.src)) || (cs.backgroundImage !== "none" && cs.backgroundImage) || el.localName;
          layer.pictureKey = [source, cs.backgroundPosition, cs.backgroundSize, cs.objectPosition, cs.objectFit, boxOf(box), layer.shown, String(cs.backgroundAttachment).includes("fixed") ? `${innerWidth} ${innerHeight}` : ""].join("|");
        }
        if (!layers.length) underPicture = layer.pictureKey;
        sampled.add(el);
        break;
      }
      const pinned = !layers.length && (pinnedOnly || layer.a < 1) && (layer.pinned ??= isPinned(el, styleOf));
      if (pinnedOnly && !layers.length && !pinned) break;
      if (pinned && layer.a < 1) translucentPinned = true;
      sampled.add(el);
      layers.push(layer);
      if (layer.a >= 1) break;
    }
    let color = page;
    for (let i = layers.length - 1; i >= 0; i--) color = blend(layers[i], color);
    return { color, translucentPinned, picture: underPicture };
  };
  const bandColor = () => {
    const width = bandWidth();
    const styleOf = oncePerElement((el) => getComputedStyle(el));
    const page = pageBackground(styleOf);
    const scrolled = window.scrollY > 0;
    const layerOf = oncePerElement((el) => {
      const box = el.getBoundingClientRect();
      if (!isBand(box, width)) return null;
      const cs = styleOf(el);
      const opacity = +cs.opacity;
      if (cs.visibility === "hidden" || cs.visibility === "collapse" || opacity === 0) return null;
      const shown = shownOpacity(el, opacity, styleOf);
      if (shown === 0) return null;
      const replaced = PICTURE_ELEMENTS.has(el.localName);
      const c = replaced ? null : parse(cs.backgroundColor);
      if (c && c.a > 0) return { r: c.r, g: c.g, b: c.b, a: c.a * (opacity >= 0 && opacity < 1 ? opacity : 1) };
      if (!replaced && (!cs.backgroundImage || cs.backgroundImage === "none")) return null;
      return { picture: true, replaced, cs, box, shown };
    });
    const xs = [0, width / 4, width / 2, (3 * width) / 4];
    const votes = new Map();
    const sampled = new Set();
    const band = { page, pinnedOnly: scrolled, sampled, styleOf, layerOf };
    let winner = null;
    let most = 0;
    let translucentPinned = false;
    const pictures = [];
    for (const x of xs) {
      const sample = bandAt(x, band);
      if (sample.translucentPinned) translucentPinned = true;
      if (sample.picture) pictures.push(sample.picture);
      const key = hex(sample.color);
      const count = (votes.get(key) || 0) + 1;
      votes.set(key, count);
      if (count > most) {
        winner = key;
        most = count;
      }
    }
    sampledBandElements = sampled;
    for (const el of sampled) {
      for (let p = el; p && p !== document.body && p !== document.documentElement; p = p.parentElement) {
        nonBandScrollers.delete(p);
      }
    }
    const root = hex(page);
    const color = (votes.get(root) || 0) >= most ? root : winner;
    const picture = !scrolled && color === root && pictures.length * 2 > xs.length ? [...new Set(pictures)].join(" ") : "";
    return { color, root, translucentPinned, picture };
  };
  let lastTheme;
  let hasTranslucentPinned = false;
  let scrolledPastTop = false;
  const reportTheme = guard((refreshPicture = false) => {
    if (!document.documentElement || !document.body) return;
    scrolledPastTop = window.scrollY > 0;
    const { color, root, translucentPinned, picture } = bandColor();
    hasTranslucentPinned = translucentPinned;
    const source = color === root ? "background" : "header";
    const key = color + source + picture;
    if (key === lastTheme && !(picture && refreshPicture)) return;
    lastTheme = key;
    send("theme", picture ? { color, source, picture: true } : { color, source });
  });
  let themeQueued = false;
  let pageThemeQueued = false;
  const PAGE_THEME_GAP_MS = 100;
  const themeTouched = (records) => {
    for (const r of records) {
      if ((r.target === document.documentElement || r.target === document.body) && r.oldValue !== r.target.getAttribute(r.attributeName)) return true;
    }
    return false;
  };
  const queueTheme = () => {
    if (themeQueued) return;
    themeQueued = true;
    nextFrame(() => {
      themeQueued = false;
      reportTheme();
    });
  };
  const scheduleTheme = () => queueTheme();
  const queuePageTheme = () => {
    if (pageThemeQueued) return;
    pageThemeQueued = true;
    after(() => {
      pageThemeQueued = false;
      queueTheme();
    }, PAGE_THEME_GAP_MS);
  };
  const themeChanged = (records) => {
    if (themeTouched(records)) queuePageTheme();
  };
  const STYLE_THEME_GAP_MS = 250;
  let styleThemeQueued = false;
  const queueStyleTheme = () => {
    if (styleThemeQueued) return;
    styleThemeQueued = true;
    after(
      () =>
        whenIdle(() => {
          styleThemeQueued = false;
          queueTheme();
        }),
      STYLE_THEME_GAP_MS,
    );
  };
  const holdsStyles = (node) => !!node && (node.localName === "style" || node.localName === "link");
  const themeMeta = (node, oldName) =>
    node.localName === "meta" && (/^theme-color$/i.test(node.getAttribute("name")) || /^theme-color$/i.test(oldName));
  let styleObserver = null;
  const styleLoaded = (e) => e.isTrusted && queueStyleTheme();
  const watchLoad = (node) => apply(nativeAddListener, node, ["load", styleLoaded]);
  const watchStyles = (node) => {
    for (const part of node.localName === "head" ? node.querySelectorAll("style, link") : [node]) watchLoad(part);
    styleObserver.observe(node, { childList: true, characterData: true, subtree: true, attributes: true, attributeOldValue: true, attributeFilter: ["media", "href", "rel", "disabled", "name", "content"] });
  };
  const watchParent = (parent) => {
    styleObserver.observe(parent, { childList: true });
    for (const node of parent.children) if (holdsStyles(node)) watchStyles(node);
  };
  let pageObserver = null;
  const watchPage = (el) => pageObserver.observe(el, { attributes: true, attributeOldValue: true, attributeFilter: ["class", "style", "data-theme"] });
  const pagePart = (r, node) => r.target === document.documentElement && (node.localName === "head" || node.localName === "body");
  const stylesChanged = guard((records) => {
    let touched = false;
    for (const r of records) {
      const inPage = r.target === document.documentElement || r.target === document.body;
      if (r.type === "attributes" && themeMeta(r.target, r.attributeName === "name" && r.oldValue)) queuePageTheme();
      if (holdsStyles(r.target) || (r.type === "characterData" && holdsStyles(r.target.parentNode))) touched = true;
      for (const node of r.addedNodes || []) {
        if (themeMeta(node)) queuePageTheme();
        if (!holdsStyles(node) && !pagePart(r, node)) continue;
        touched = true;
        if (node.localName === "body") {
          watchPage(node);
          watchParent(node);
        } else if (inPage) watchStyles(node);
        else watchLoad(node);
      }
      for (const node of r.removedNodes || []) {
        if (themeMeta(node)) queuePageTheme();
        if (holdsStyles(node) || pagePart(r, node)) touched = true;
      }
    }
    if (touched) queueStyleTheme();
  });
  const startStyleTheme = () => {
    addEventListener("focus", (e) => e.isTrusted && queueStyleTheme());
    document.addEventListener("visibilitychange", (e) => e.isTrusted && !document.hidden && queueStyleTheme());
    styleObserver = new NativeMutationObserver(stylesChanged);
    if (document.head) watchStyles(document.head);
    for (const parent of [document.documentElement, document.body]) if (parent) watchParent(parent);
  };
  const startTheme = () => {
    reportTheme();
    pageObserver = new NativeMutationObserver(themeChanged);
    guard(startStyleTheme)();
    for (const el of [document.documentElement, document.body]) if (el) watchPage(el);
    for (const ms of [300, 1000, 3000]) after(() => whenIdle(scheduleTheme), ms);
  };
  onReady(startTheme);
  const resetScrollBandCaches = () => {
    nonBandScrollers = new WeakMap();
    bandScrollers = new WeakSet();
  };
  const resendTheme = () => {
    resetScrollBandCaches();
    lastTheme = undefined;
    reportTheme();
  };
  addEventListener("pageshow", (e) => e.isTrusted && e.persisted && resendTheme());
  document.addEventListener("prerenderingchange", (e) => e.isTrusted && resendTheme());
  addEventListener("load", (e) => e.isTrusted && scheduleTheme());
  const bandClockNow = clock && clock.now;
  const bandNow = () => (bandClockNow ? apply(bandClockNow, clock, []) : 0);
  let bandSampleQueued = false;
  let bandSampleDelay = 0;
  let lastBandSample = -Infinity;
  let scrollSettle = 0;
  let bandScrollPending = false;
  let pageScrollPending = false;
  let pendingUnclassifiedScrollers = new Map();
  let offBandSampleDelay = 0;
  const isPriorityTransitionTarget = (el) => {
    if (!el || el === document.documentElement || el === document.body) return true;
    for (const sampled of sampledBandElements) {
      if (sampled === el || (typeof el.contains === "function" && el.contains(sampled))) return true;
    }
    return false;
  };
  const elementTouchesBand = (el, width) => {
    const box = el.getBoundingClientRect();
    if (box.width === 0 && box.height === 0) return null;
    if (box.top > BAND_PROBE_Y || box.bottom < 0) return false;
    const xs = [0, width / 4, width / 2, (3 * width) / 4];
    for (const x of xs) {
      if (box.left <= x + BAND_EDGE_SLOP && box.right >= x - BAND_EDGE_SLOP) return true;
    }
    return false;
  };
  const sampleBand = () => {
    bandSampleQueued = false;
    bandSampleDelay = 0;
    bandScrollPending = false;
    pageScrollPending = false;
    pendingUnclassifiedScrollers = new Map();
    apply(clearTimer, window, [scrollSettle]);
    scrollSettle = 0;
    apply(clearTimer, window, [offBandSampleDelay]);
    offBandSampleDelay = 0;
    lastBandSample = bandNow();
    reportTheme();
  };
  const queueBandSample = (throttled) => {
    const run = () => {
      bandSampleDelay = 0;
      nextFrame(() => after(sampleBand, 0));
    };
    if (bandSampleQueued) {
      if (throttled || !bandSampleDelay) return;
      apply(clearTimer, window, [bandSampleDelay]);
      run();
      return;
    }
    bandSampleQueued = true;
    const wait = throttled ? Math.max(0, lastBandSample + BAND_SAMPLE_GAP_MS - bandNow()) : 0;
    if (wait > 0) bandSampleDelay = after(run, wait);
    else run();
  };
  const queueOffBandSample = () => {
    if (offBandSampleDelay || bandSampleQueued) return;
    const wait = Math.max(150, lastBandSample + OFF_BAND_RESAMPLE_GAP_MS - bandNow());
    offBandSampleDelay = after(() => {
      offBandSampleDelay = 0;
      queueBandSample(false);
    }, wait);
  };
  const settleScrollBand = guard(() => {
    scrollSettle = 0;
    const hadPageScroll = pageScrollPending;
    const hadKnownBandScroll = bandScrollPending;
    let needsSample = hadKnownBandScroll || hadPageScroll;
    bandScrollPending = false;
    pageScrollPending = false;
    const unclassified = pendingUnclassifiedScrollers;
    pendingUnclassifiedScrollers = new Map();
    let newestClassifiedBandAt = -Infinity;
    if (unclassified.size > 0) {
      const width = document.documentElement ? bandWidth() : 0;
      const now = bandNow();
      for (const [target, scrolledAt] of unclassified) {
        if (!target || typeof target !== "object") {
          needsSample = true;
          continue;
        }
        if (target === document.body || bandScrollers.has(target) || isPriorityTransitionTarget(target)) {
          if (scrolledAt > newestClassifiedBandAt) newestClassifiedBandAt = scrolledAt;
          needsSample = true;
          continue;
        }
        if (typeof target.getBoundingClientRect === "function" && document.documentElement) {
          const touches = elementTouchesBand(target, width);
          if (touches === true) {
            bandScrollers.add(target);
            if (scrolledAt > newestClassifiedBandAt) newestClassifiedBandAt = scrolledAt;
            needsSample = true;
          } else {
            if (touches === false) nonBandScrollers.set(target, now);
            queueOffBandSample();
          }
        } else {
          bandScrollers.add(target);
          if (scrolledAt > newestClassifiedBandAt) newestClassifiedBandAt = scrolledAt;
          needsSample = true;
        }
      }
    }
    if (!needsSample) return;
    if (!hadPageScroll && !hadKnownBandScroll && newestClassifiedBandAt > -Infinity) {
      const since = bandNow() - newestClassifiedBandAt;
      if (since >= 0 && since < 150) {
        bandScrollPending = true;
        scrollSettle = after(settleScrollBand, Math.max(1, 150 - since));
        return;
      }
    }
    queueBandSample(false);
  });
  const scrollTheme = (e) => {
    const target = e && e.target;
    const pageScrolled = target === document || target === document.documentElement || target === document.scrollingElement;
    if (!pageScrolled) {
      const now = bandNow();
      const isObj = typeof target === "object" && target !== null;
      if (isObj && now - nonBandScrollers.get(target) < NON_BAND_SCROLLER_TTL_MS) {
        queueOffBandSample();
        return;
      }
      if (isObj && (target === document.body || bandScrollers.has(target))) {
        bandScrollPending = true;
        apply(clearTimer, window, [scrollSettle]);
        scrollSettle = after(settleScrollBand, 150);
        return;
      }
      if (isObj) {
        pendingUnclassifiedScrollers.set(target, now);
      } else {
        bandScrollPending = true;
      }
      if (!scrollSettle) scrollSettle = after(settleScrollBand, 150);
      return;
    }
    pageScrollPending = true;
    apply(clearTimer, window, [scrollSettle]);
    scrollSettle = after(settleScrollBand, 150);
    const past = window.scrollY > 0;
    if (past !== scrolledPastTop) queueBandSample(false);
    else if (hasTranslucentPinned) queueBandSample(true);
  };
  let transitionTargets = new Set();
  let transitionSampleQueued = false;
  let transitionSampleDelay = 0;
  let transitionPriority = false;
  let lastTransitionCheck = -Infinity;
  let lastTransitionHit = true;
  const transitionTouchesBand = (el, width) => {
    if (!el) return false;
    if (isPriorityTransitionTarget(el)) return true;
    if (el.isConnected === false) return false;
    if (typeof el.getBoundingClientRect !== "function") return false;
    const box = el.getBoundingClientRect();
    const wideEnough = box.width >= width / 3 && (box.left <= BAND_EDGE_SLOP || box.right >= width - BAND_EDGE_SLOP);
    return wideEnough && box.top <= BAND_PROBE_Y && box.bottom >= 0;
  };
  const flushTransitionSample = guard(() => {
    transitionSampleQueued = false;
    transitionSampleDelay = 0;
    transitionPriority = false;
    const now = bandNow();
    lastTransitionCheck = now;
    const targets = transitionTargets;
    transitionTargets = new Set();
    if (!document.documentElement || !document.body) return;
    const width = bandWidth();
    for (const target of targets) {
      if (transitionTouchesBand(target, width)) {
        lastTransitionHit = true;
        lastBandSample = now;
        reportTheme();
        return;
      }
    }
    lastTransitionHit = false;
  });
  const scheduleTransitionCheck = (priority) => {
    const gap = priority || lastTransitionHit ? BAND_SAMPLE_GAP_MS : BAND_TRANSITION_MISS_GAP_MS;
    const anchor = Math.max(lastBandSample, lastTransitionCheck);
    const wait = Math.max(0, anchor + gap - bandNow());
    const run = () => {
      transitionSampleDelay = 0;
      nextFrame(() => after(flushTransitionSample, 0));
    };
    if (wait > 0) transitionSampleDelay = after(run, wait);
    else run();
  };
  const transitionTheme = (e) => {
    if (!e || !BAND_TRANSITION_PROPERTIES.has(e.propertyName)) return;
    const target = e.target;
    if (!target || target === window) return;
    const priority = isPriorityTransitionTarget(target);
    if (!priority && target.isConnected === false) return;
    transitionTargets.add(target);
    if (transitionSampleQueued) {
      if (priority && !transitionPriority && transitionSampleDelay) {
        transitionPriority = true;
        apply(clearTimer, window, [transitionSampleDelay]);
        transitionSampleDelay = 0;
        scheduleTransitionCheck(true);
      }
      return;
    }
    transitionSampleQueued = true;
    transitionPriority = priority;
    scheduleTransitionCheck(priority);
  };
  addEventListener("scroll", scrollTheme, { passive: true, capture: true });
  addEventListener("transitionend", transitionTheme, { passive: true, capture: true });
  addEventListener("resize", () => {
    resetScrollBandCaches();
    scheduleTheme();
  });
  matchMedia("(prefers-color-scheme: dark)").addEventListener("change", scheduleTheme);
  const ROUTE_SETTLE_MS = 300;
  let routeSettle = 0;
  api.resample = guard(() => {
    resetScrollBandCaches();
    scheduleTheme();
    apply(clearTimer, window, [routeSettle]);
    routeSettle = after(() => whenIdle(scheduleTheme), ROUTE_SETTLE_MS);
  });
  api.resend = guard(resendTheme);
})();
)JS";

}

#endif
