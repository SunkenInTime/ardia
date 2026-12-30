import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { describe, test } from "node:test";
import { fileURLToPath } from "node:url";
import vm from "node:vm";

const ROOT = fileURLToPath(new URL("../", import.meta.url));
const NATIVE_SOURCE = "apps/ios/ArdiaRuntime/Sources/ArdiaRuntime/NightShade.swift";
const ANDROID_SOURCE = "mobile/shared/android/src/main/assets/ardia-browser/night-shade.js";
const STYLE_ID = "ardia-night-shade";
const WHITE = "rgb(255, 255, 255)";
const DARK = "rgb(17, 17, 17)";
const TRANSPARENT = "rgba(0, 0, 0, 0)";

function pageScript(path) {
  const swift = readFileSync(`${ROOT}${path}`, "utf8");
  const literal = /#"""\n([\s\S]*?)\n\s*"""#/.exec(swift);
  assert.ok(literal, `${path} holds the page script as a raw multi-line string`);
  return literal[1];
}

function bake(source, placeholder, state) {
  return source.replace(placeholder, JSON.stringify(state ?? null));
}

class FakeElement {
  constructor(tagName) {
    this.tagName = tagName.toUpperCase();
    this.id = "";
    this.textContent = "";
    this.children = [];
    this.parentNode = null;
    this.sheet = null;
    this.background = null;
    this.disabled = false;
    this.edges = { left: 0, right: 400 };
    this.clientWidth = 400;
  }

  getBoundingClientRect() {
    return this.edges;
  }

  getContext() {
    let pixel = [0, 0, 0];
    return {
      fillStyle: "#000",
      fillRect() {
        const [r, g, b, alpha = 1] = this.fillStyle === "#fff" ? [255, 255, 255] : this.fillStyle.match(/[\d.]+/g).map(Number);
        pixel = [r, g, b].map((value, index) => Math.round(value * alpha + pixel[index] * (1 - alpha)));
      },
      getImageData: () => ({ data: Uint8ClampedArray.of(...pixel, 255) }),
    };
  }

  appendChild(child) {
    child.parentNode = this;
    this.children.push(child);
    return child;
  }

  remove() {
    if (!this.parentNode) return;
    this.parentNode.children = this.parentNode.children.filter((child) => child !== this);
    this.parentNode = null;
  }
}

function find(element, id) {
  if (element.id === id) return element;
  for (const child of element.children) {
    const found = find(child, id);
    if (found) return found;
  }
  return null;
}

function createPage({ host, prefersDark = true, handlerName, inlineBackground = TRANSPARENT }) {
  const root = new FakeElement("html");
  const page = {
    root,
    head: null,
    body: null,
    readyState: "loading",
    posted: [],
    pendingAnswers: [],
    observers: [],
    frames: [],
    listeners: { document: [], window: [] },
  };

  const backgroundOf = (element) => {
    if (element !== root) return inlineBackground;
    if (find(root, STYLE_ID)) return WHITE;
    return TRANSPARENT;
  };

  const receive = (name, sent) => {
    const body = JSON.parse(JSON.stringify(sent));
    page.posted.push({ name, body });
    if (name !== handlerName || body.type !== "nightShade") return Promise.resolve(true);
    return new Promise((resolve) => page.pendingAnswers.push(resolve));
  };

  const addListener = (target) => (type, listener, capture) => {
    page.listeners[target].push({ type, listener, capture: capture === true });
  };

  const document = {
    get readyState() {
      return page.readyState;
    },
    documentElement: root,
    get head() {
      return page.head;
    },
    get body() {
      return page.body;
    },
    getElementById: (id) => find(root, id),
    createElement: (tagName) => new FakeElement(tagName),
    querySelectorAll: () => [],
    addEventListener: addListener("document"),
  };

  class FakeObserver {
    constructor(callback) {
      this.callback = callback;
      this.active = false;
      page.observers.push(this);
    }

    observe() {
      this.active = true;
    }

    disconnect() {
      this.active = false;
    }
  }

  const sandbox = {
    document,
    location: { hostname: host },
    getComputedStyle: (element) => ({ colorScheme: "", backgroundColor: backgroundOf(element) }),
    matchMedia: () => ({ matches: prefersDark, addEventListener() {} }),
    addEventListener: addListener("window"),
    MutationObserver: FakeObserver,
    requestAnimationFrame: (callback) => page.frames.push(callback),
    webkit: {
      messageHandlers: new Proxy({}, { get: (_, name) => ({ postMessage: (body) => receive(String(name), body) }) }),
    },
  };
  sandbox.window = sandbox;
  page.context = vm.createContext(sandbox);

  const mutate = () => {
    for (const observer of page.observers.filter((candidate) => candidate.active)) observer.callback([], observer);
  };
  const dispatch = (target, type, event, onlyCapturing = false) => {
    const entries = page.listeners[target].filter((entry) => entry.type === type && (!onlyCapturing || entry.capture));
    for (const entry of entries) entry.listener(event);
  };

  return Object.assign(page, {
    run(source) {
      vm.runInContext(source, page.context);
    },
    startHead() {
      page.head = root.appendChild(new FakeElement("head"));
      mutate();
    },
    startBody() {
      page.body = root.appendChild(new FakeElement("body"));
      mutate();
    },
    domContentLoaded() {
      page.readyState = "interactive";
      dispatch("document", "DOMContentLoaded", {});
    },
    loadEvent() {
      page.readyState = "complete";
      dispatch("window", "load", {});
    },
    drawFrame() {
      for (const callback of page.frames.splice(0)) callback();
    },
    resize(width) {
      root.clientWidth = width;
      dispatch("window", "resize", {});
    },
    returnFromPageCache() {
      dispatch("window", "pageshow", { persisted: true });
    },
    answerNative(answer) {
      for (const resolve of page.pendingAnswers.splice(0)) resolve(answer);
    },
    isShaded: () => find(root, STYLE_ID) !== null,
    asked: () => page.posted.filter((message) => message.body.type === "nightShade").length,
    reports: () => page.posted.filter((message) => message.body.type !== "nightShade").map((message) => message.body),
    async flush() {
      await new Promise((resolve) => setImmediate(resolve));
    },
  });
}

function nativePage({ start, host = "light.example", ...options }) {
  const page = createPage({ host, handlerName: "ardiaNightShade", ...options });
  page.run(bake(pageScript(NATIVE_SOURCE), "__ARDIA_NIGHT_SHADE_START__", start));
  return page;
}

for (const phone of ["iPhone", "Android"]) {
  test(`Night Shade on ${phone} reads modern backgrounds and ignores faint or unavailable pixels`, () => {
    const start = { host: "modern.example", mode: "always" };
    const source = phone === "iPhone"
      ? bake(pageScript(NATIVE_SOURCE), "__ARDIA_NIGHT_SHADE_START__", start)
      : `(${readFileSync(`${ROOT}${ANDROID_SOURCE}`, "utf8")})(${JSON.stringify(start)})`;
    const inlineBackground = "oklch(0.19 0.02 235.5)";
    const shaded = (getContext) => {
      const page = createPage({ host: start.host, inlineBackground });
      page.context.document.createElement = (tag) => tag === "canvas" ? { getContext } : new FakeElement(tag);
      page.run(source);
      page.startHead();
      page.startBody();
      page.domContentLoaded();
      return page.isShaded();
    };
    const pixel = (alpha) => () => ({
      fillRect() {
        this.painted = this.fillStyle;
      },
      getImageData() {
        return { data: Uint8ClampedArray.of(10, 21, 28, this.painted === inlineBackground ? alpha : 0) };
      },
    });
    assert.equal(shaded(pixel(255)), false);
    assert.equal(shaded(pixel(25)), true);
    assert.equal(shaded(() => null), true);
    assert.equal(shaded(() => ({
      fillRect() {},
      getImageData() { throw new Error("blocked"); },
    })), true);
  });
}

describe("the native iPhone app's Night Shade script", () => {
  const light = { host: "light.example", mode: "always", knownDark: false };

  test("shades a page before its first paint without waiting for native to answer", async () => {
    const page = nativePage({ start: light });
    assert.equal(page.isShaded(), true, "shaded at document start");
    page.startHead();
    page.startBody();
    await page.flush();
    assert.equal(page.isShaded(), true, "still shaded when the body can first paint");
    assert.equal(page.asked(), 0, "the mode was given, so native was not asked");
  });

  test("keeps the shade on a page that measures light and tells native", async () => {
    const page = nativePage({ start: light, inlineBackground: WHITE });
    page.startHead();
    page.startBody();
    page.domContentLoaded();
    await page.flush();
    assert.equal(page.isShaded(), true);
    assert.deepEqual(page.reports().at(-1), { type: "nightShadeState", active: true, dark: false, surface: [41, 41, 41] });

    const turnedLight = nativePage({ start: { ...light, knownDark: true }, inlineBackground: WHITE });
    turnedLight.startHead();
    turnedLight.startBody();
    turnedLight.domContentLoaded();
    turnedLight.drawFrame();
    assert.equal(turnedLight.isShaded(), true);
    assert.deepEqual(turnedLight.reports(), [{ type: "nightShadeState", active: true, dark: false, surface: [41, 41, 41] }], "a late first frame reports nothing");
  });

  test("reports the shaded color at the page's edge, and again when the page is resized or comes back", () => {
    const open = (inlineBackground) => {
      const page = nativePage({ start: light, inlineBackground });
      page.startHead();
      page.startBody();
      assert.equal(page.reports().at(-1).surface, null, "unknown while the page loads");
      page.domContentLoaded();
      return page;
    };
    assert.deepEqual(open("rgb(255, 241, 229)").reports().at(-1).surface, [61, 49, 41]);
    assert.deepEqual(open("rgb(255, 255, 0)").reports().at(-1).surface, [72, 72, 41], "each filter step clamps");
    assert.deepEqual(open("rgba(255, 241, 229, 0.5)").reports().at(-1).surface, open("rgb(255, 248, 242)").reports().at(-1).surface);
    const page = open("rgb(255, 241, 229)");
    page.resize(900);
    assert.deepEqual(page.reports().at(-1), { type: "nightShadeState", active: true, dark: null, surface: [41, 41, 41] });
    page.body.edges = { left: 8, right: 408 };
    page.resize(400);
    assert.deepEqual(page.reports().at(-1).surface, [41, 41, 41], "a shifted body leaves html showing beside it");
    page.body.edges = { left: -0.4, right: 399.6 };
    const before = page.reports().length;
    page.returnFromPageCache();
    assert.equal(page.reports().length, before + 1);
    assert.deepEqual(page.reports().at(-1), { type: "nightShadeState", active: true, dark: false, surface: [61, 49, 41] });
  });

  test("lifts the shade from a page that turns out to have its own dark look", async () => {
    const page = nativePage({ start: light, inlineBackground: DARK });
    page.startHead();
    page.startBody();
    page.domContentLoaded();
    await page.flush();
    assert.equal(page.isShaded(), false);
    assert.deepEqual(page.reports().at(-1), { type: "nightShadeState", active: false, dark: true, surface: null });
  });

  test("leaves a site it knows is dark alone", async () => {
    const page = nativePage({ start: { ...light, knownDark: true }, inlineBackground: DARK });
    assert.deepEqual(page.reports(), [], "the last page is still on screen");
    page.drawFrame();
    assert.deepEqual(page.reports(), [{ type: "nightShadeState", active: false, dark: null, surface: null }], "clears the last page's color");
    page.startHead();
    page.startBody();
    assert.equal(page.isShaded(), false);
    page.domContentLoaded();
    await page.flush();
    assert.equal(page.isShaded(), false);
  });

  test("never shades a site that is off", async () => {
    const page = nativePage({ start: { ...light, mode: "disabled" }, inlineBackground: WHITE });
    assert.deepEqual(page.reports(), [], "the last page is still on screen");
    page.drawFrame();
    assert.deepEqual(page.reports(), [{ type: "nightShadeState", active: false, dark: null, surface: null }], "clears the last page's color");
    page.startHead();
    page.startBody();
    page.domContentLoaded();
    await page.flush();
    assert.equal(page.isShaded(), false);
    page.head.appendChild(new FakeElement("style")).id = STYLE_ID;
    page.resize(500);
    assert.equal(page.reports().at(-1).active, false, "a page's own element with the style's id changes nothing");
  });

  test("in automatic mode shades only when the system is dark", () => {
    const automatic = { ...light, mode: "automatic" };
    assert.equal(nativePage({ start: automatic, prefersDark: true }).isShaded(), true);
    assert.equal(nativePage({ start: automatic, prefersDark: false }).isShaded(), false);
  });

  test("does not trust a start state that was baked for another host", async () => {
    const page = nativePage({ start: { ...light, host: "other.example" } });
    assert.equal(page.isShaded(), false);
    await page.flush();
    assert.equal(page.asked(), 1, "it asks native for the real host");
    page.answerNative({ mode: "always", knownDark: false });
    await page.flush();
    assert.equal(page.isShaded(), true);
  });

  test("matches the baked host the way site settings do, ignoring www and case", () => {
    const page = nativePage({ start: light, host: "WWW.Light.Example" });
    assert.equal(page.isShaded(), true);
    assert.equal(page.asked(), 0);
  });

  test("without a start state it asks native and shades once native answers", async () => {
    const page = nativePage({ start: null });
    page.startHead();
    page.startBody();
    await page.flush();
    assert.equal(page.asked(), 1);
    assert.equal(page.isShaded(), false);
    page.answerNative({ mode: "always", knownDark: false });
    await page.flush();
    assert.equal(page.isShaded(), true);
  });

  test("a later setting change still updates the open page", async () => {
    const page = nativePage({ start: light, inlineBackground: WHITE });
    page.startHead();
    page.startBody();
    page.domContentLoaded();
    await page.flush();
    page.run(`window.__ardiaNightShade("disabled")`);
    assert.equal(page.isShaded(), false);
    page.run(`window.__ardiaNightShade("always")`);
    assert.equal(page.isShaded(), true);
  });
});

const shadeCss = (source) => vm.runInNewContext(/const CSS = ([\s\S]*?);\n/.exec(source)[1]);
const PHONE_CSS = {
  iPhone: shadeCss(pageScript(NATIVE_SOURCE)),
  Android: shadeCss(readFileSync(`${ROOT}${ANDROID_SOURCE}`, "utf8")),
};

const STEPS = {
  invert: (amount) => (value) => amount + value * (1 - 2 * amount),
  "hue-rotate": () => (value) => value,
  contrast: (amount) => (value) => (value - 0.5) * amount + 0.5,
  brightness: (amount) => (value) => value * amount,
};

function throughFilter(steps, grey) {
  const shown = steps.reduce((value, [, name, amount]) => Math.min(1, Math.max(0, STEPS[name](Number(amount))(value))), grey);
  return Math.round(shown * 255);
}

function isPicture(css, style) {
  const selector = css.split("}")[1].split("{")[0].split(",").find((part) => part.startsWith(":not(html)"));
  const parts = [...selector.matchAll(/(:not\()?\[style\*="([^"]+)"\]\)?/g)];
  assert.equal(`:not(html)${parts.map(([part]) => part).join("")}`, selector, "older Android WebViews drop the whole rule over a list in :not()");
  return parts.every(([, not, text]) => style.includes(text) !== Boolean(not));
}

for (const [phone, css] of Object.entries(PHONE_CSS)) {
  describe(`Night Shade's colours on ${phone}`, () => {
    test("an inline background is a picture unless it is none", () => {
      for (const value of ["url(a.jpg)", "var(--photo)", "image-set(url(a.jpg) 1x)"]) assert.equal(isPicture(css, `background-image:${value}`), true, value);
      for (const style of ["background-image:none", "background-image: none"]) assert.equal(isPicture(css, style), false, style);
    });

    test("brightness is the last step of the page filter, because WebKit otherwise turns some pages black", () => {
      const steps = [...css.split("!important")[0].matchAll(/([a-z-]+)\(([\d.]+)/g)];
      assert.equal(steps.at(-1)[1], "brightness");
      assert.equal(throughFilter(steps, 1), 0x29, "a white page matches the native surfaces");
      assert.equal(throughFilter(steps, 0), 0xff, "black text turns white");
    });
  });
}

function shadedPixel(css, rgb) {
  const steps = [...css.split("!important")[0].matchAll(/([a-z-]+)\(([\d.]+)/g)];
  const luma = [0.213, 0.715, 0.072];
  const halfTurn = (color) => color.map((_, row) => color.reduce((sum, value, column) => sum + value * (2 * luma[column] - (row === column ? 1 : 0)), 0));
  const shown = steps.reduce((color, [, name, amount]) => {
    const next = name === "hue-rotate" ? halfTurn(color) : color.map(STEPS[name](Number(amount)));
    return next.map((value) => Math.min(1, Math.max(0, value)));
  }, rgb.map((value) => value / 255));
  return shown.map((value) => Math.round(value * 255));
}

test("the color iPhone puts around a page is the one its filter gives the page", () => {
  for (const rgb of [[255, 255, 255], [255, 241, 229], [255, 255, 0], [230, 240, 255], [200, 220, 200]]) {
    const page = nativePage({ start: { host: "light.example", mode: "always", knownDark: false }, inlineBackground: `rgb(${rgb.join(", ")})` });
    page.startHead();
    page.startBody();
    page.domContentLoaded();
    const reported = page.reports().at(-1).surface;
    const drawn = shadedPixel(PHONE_CSS.iPhone, rgb);
    assert.ok(drawn.every((value, index) => Math.abs(value - reported[index]) <= 1), `rgb(${rgb}) is drawn as ${drawn} and reported as ${reported}`);
  }
});

test("both phones shade pages with the same CSS", () => {
  assert.equal(PHONE_CSS.iPhone, PHONE_CSS.Android);
});
