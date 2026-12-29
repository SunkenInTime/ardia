import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (path) => readFileSync(new URL(path, import.meta.url), "utf8");
const world = read("../assets/webkit/world.js");
const rust = read("../src/site_settings.rs");
const from = world.indexOf("  const PLAY_REQUEST_LIFESPAN_MS");
const rule = world.slice(from, world.indexOf("  const listen = (m) => {", from));
const switchOn = world.slice(world.indexOf("    blockAutoplay() {"), world.indexOf("    mute(on) {"));
const pushed = /PUSHED_ADDRESSES: &str = r#"([\s\S]*?)"#;/.exec(rust)[1];
assert.ok(rule.includes("askedPlayback") && switchOn.includes("askedPlayback("));
const shadowRoots = /SHADOW_ROOTS: &str = r#"([\s\S]*?)"#;/.exec(rust)[1];
const NAMES = ["Document", "Node", "Element", "MouseEvent", "HTMLMediaElement", "window", "location", "document", "history", "History", "EventTarget", "Event", "HTMLAnchorElement", "addEventListener", "Date"];
const inPage = (code) => new Function(`{ ${NAMES.join(", ")} }`, code);
const tellPushes = inPage(pushed);
const tellShadowRoots = inPage(shadowRoots);
const theRule = inPage(` const isTop = true; const playing = (m) => !m.paused;\n${rule}\nreturn { on: { ${switchOn} }, askedPlay: () => askedPlay };`);

const ofArdia = world.slice(world.indexOf("    media(action, seconds) {"), world.indexOf("    pictureInPicture(on,"));
const askingActions = new Function("askedPlay", "m", "state", `const allMedia = () => [m], active = ([one]) => one, pageActions = [], sessionState = () => state, playing = (one) => !one.paused, schedule = () => {}; return { ${ofArdia} };`);

test("Ardia's own Play, Next and Previous ask for a video, and pausing with the same button doesn't", () => {
  const asks = (action, paused, state = "none") => {
    let asked = 0;
    const m = { paused, play: () => (m.paused = false), pause: () => (m.paused = true) };
    askingActions({ ask: () => asked++ }, m, state).media(action);
    return asked;
  };
  for (const action of ["play", "toggle", "next", "previous"]) assert.equal(asks(action, true), 1, action);
  assert.equal(asks("toggle", false), 0);
  assert.equal(asks("toggle", true, "playing"), 0);
  assert.equal(asks("pause", false), 0);
  askingActions(null, { paused: true, play() {} }, "none").media("toggle");
});

const HOME = "https://video.test/";
const at = (id) => `${HOME}watch?v=${id}`;

const tell = (heardHere, event) => heardHere?.[event.type]?.forEach((run) => run(event));

class EventTarget {
  constructor(heardHere = {}) {
    this.heardHere = heardHere;
  }
  addEventListener(type, run, options) {
    const { heardHere } = this;
    const all = heardHere[type] ?? [];
    const one = options?.once ? (event) => ((heardHere[type] = heardHere[type].filter((other) => other !== one)), run(event)) : run;
    if (!all.includes(one)) heardHere[type] = [...all, one];
  }
  dispatchEvent(event) {
    tell(this.heardHere, event);
    return !event.defaultPrevented;
  }
}
class Event {
  constructor(type) {
    this.type = type;
  }
}
class MouseEvent extends Event {
  constructor(type, { relatedTarget = null } = {}) {
    super(type);
    this.relatedTarget = relatedTarget;
  }
  preventDefault() {
    this.defaultPrevented = true;
  }
}
class Node extends EventTarget {
  appendChild(child) {
    (this.added ??= []).push(child);
    child.root = this;
  }
  getRootNode() {
    return this.root ?? this;
  }
}
class AnyElement extends Node {
  remove() {
    this.root = null;
  }
}
class Document extends EventTarget {
  createElement() {
    return new AnyElement();
  }
}
class HTMLAnchorElement {
  constructor(href) {
    this.href = href;
  }
}
class HTMLMediaElement extends AnyElement {
  constructor(src, root, ownerDocument, hearsInDocument) {
    super();
    this.currentSrc = src;
    this.paused = true;
    this.home = root;
    this.ownerDocument = ownerDocument;
    this.hears = root ? this.hearsInRoot : hearsInDocument;
  }
  hearsInRoot(event) {
    tell(this.home?.heardHere, event);
    tell(this.heardHere, event);
  }
  pause() {
    if (this.paused) return;
    this.paused = true;
    this.hears({ type: "pause", target: this, isTrusted: true });
  }
  play() {
    if (!this.paused) return !this.paused;
    this.paused = false;
    this.hears({ type: "play", target: this, isTrusted: true });
    return !this.paused;
  }
  load(next) {
    this.paused = true;
    this.currentSrc = next;
    this.hears({ type: "emptied", target: this, isTrusted: true });
  }
  fallBackTo(next) {
    this.currentSrc = next;
    this.hears({ type: "loadedmetadata", target: this, isTrusted: true });
  }
}

const page = (navigationApi, ruleFirst = false) => {
  let time = 0;
  const heard = {};
  const emit = (type, event) => tell(heard, { type, isTrusted: true, ...event });
  const location = { href: HOME };
  const goTo = (_, __, url) => (location.href = url);
  const history = { pushState: goTo, replaceState: goTo };
  const History = { prototype: history };
  const Element = { prototype: { attachShadow: () => new Node(), remove: AnyElement.prototype.remove } };
  const document = new Document(heard);
  const addEventListener = (type, run, options) => document.addEventListener(type, run, options);
  const window = { addEventListener, location, document };
  if (navigationApi) window.navigation = new EventTarget(heard);
  const box = { Document, Node, Element, MouseEvent, HTMLMediaElement, window, location, document, history, History, EventTarget, Event, HTMLAnchorElement, addEventListener, Date: { now: () => time } };
  if (!navigationApi) tellPushes(box);
  if (!ruleFirst) tellShadowRoots(box);
  const { on, askedPlay } = theRule(box);
  on.blockAutoplay();
  if (ruleFirst) tellShadowRoots(box);
  const { heard: hearsInDocument, ask } = askedPlay();
  return {
    video: (src, root) => new HTMLMediaElement(src, root, document, hearsInDocument),
    document,
    shadowRoot: () => Element.prototype.attachShadow.call(new AnyElement(), { mode: "closed" }),
    address: () => location.href,
    askFromArdia: ask,
    goAround: (url) => (location.href = url),
    wait: (ms) => (time += ms),
    press: (href, type = "pointerdown", key) => emit(type, { key, composedPath: () => (href ? [{}, new HTMLAnchorElement(href)] : [{}]) }),
    pressInFrame: (root) => {
      const event = { type: "pointerdown", isTrusted: true, composedPath: () => [{}, root] };
      root.heardHere.pointerdown.forEach((run) => run(event));
    },
    pressInClosedRoot: (root, href, onTheWay = () => {}) => {
      let path = [{}];
      const event = { type: "pointerdown", isTrusted: true, composedPath: () => path };
      heard.pointerdown.forEach((run) => run(event));
      onTheWay(event);
      path = [href ? new HTMLAnchorElement(href) : {}, root];
      root.heardHere.pointerdown.forEach((run) => run(event));
    },
    push: (url) => {
      history.pushState(null, "", url);
      if (navigationApi) emit("currententrychange", { navigationType: "push" });
    },
    replace: (url) => {
      history.replaceState(null, "", url);
      if (navigationApi) emit("currententrychange", { navigationType: "replace" });
    },
    back: (url) => {
      location.href = url;
      emit(navigationApi ? "currententrychange" : "popstate", { navigationType: "traverse" });
    },
  };
};

for (const navigationApi of [true, false]) {
  const kind = navigationApi ? "with the Navigation API" : "without the Navigation API";

  test(`a video opened by a link inside the page waits, and a click on Play starts it (${kind})`, () => {
    const p = page(navigationApi);
    const m = p.video("a");
    p.press(at(1));
    p.push(at(1));
    assert.equal(m.play(), false);
    p.wait(8000);
    p.press();
    assert.equal(m.play(), true);
  });

  test(`a video that starts just before its link changes the address is stopped and stays stopped (${kind})`, () => {
    const p = page(navigationApi);
    const m = p.video("a");
    p.press(at(1));
    assert.equal(m.play(), true);
    p.wait(20);
    p.push(at(1));
    assert.equal(m.paused, true);
    assert.equal(m.play(), false);
  });

  test(`a video its link starts and pauses before the address changes doesn't resume by itself (${kind})`, () => {
    const p = page(navigationApi);
    const m = p.video("a");
    p.press(at(1));
    assert.equal(m.play(), true);
    m.pause();
    p.push(at(1));
    assert.equal(m.play(), false);
    p.press();
    assert.equal(m.play(), true);
  });

  test(`the next video waits, whether the page moves on or goes back (${kind})`, () => {
    for (const move of ["push", "back"]) {
      const p = page(navigationApi);
      const m = p.video("a");
      p.press();
      assert.equal(m.play(), true);
      p.wait(60_000);
      p[move](at(2));
      m.load("b");
      assert.equal(m.play(), false, move);
    }
  });

  test(`a play button may change the address, and what plays goes on (${kind})`, () => {
    const p = page(navigationApi);
    const m = p.video("a");
    p.press();
    p.push(at(1));
    assert.equal(m.play(), true);
    p.wait(60_000);
    p.push(at(2));
    assert.equal(m.paused, false);
    m.pause();
    assert.equal(m.play(), true, "the same video resumes, as with a media key");
  });

  test(`a video started with Play goes on when the address changes after the five seconds (${kind})`, () => {
    const p = page(navigationApi);
    const [m, other] = [p.video("a"), p.video("b")];
    p.press();
    p.wait(1000);
    assert.equal(m.play(), true);
    assert.equal(other.play(), true);
    p.wait(4500);
    p.push(at(1));
    assert.equal(m.paused, false, "the one somebody asked for");
    assert.equal(other.paused, true, "a second one started with it");
  });

  test(`one click on Play covers one change of the address, not the next video too (${kind})`, () => {
    const p = page(navigationApi);
    const m = p.video("a");
    p.press();
    p.push(at(1));
    assert.equal(m.play(), true);
    p.wait(2000);
    p.push(at(2));
    assert.equal(m.paused, false);
    m.load("b");
    assert.equal(m.play(), false);
  });

  test(`the next video in the same player isn't the one somebody chose (${kind})`, () => {
    const p = page(navigationApi);
    const m = p.video("a");
    p.press();
    p.push(at(1));
    assert.equal(m.play(), true);
    p.wait(1000);
    m.load("b");
    assert.equal(m.play(), true);
    p.push(at(2));
    assert.equal(m.paused, true);
  });

  test(`a video its link started long before the address changes keeps playing, and once paused it waits (${kind})`, () => {
    const p = page(navigationApi);
    const [m, paused] = [p.video("a"), p.video("b")];
    p.press(at(1));
    assert.equal(m.play(), true);
    assert.equal(paused.play(), true);
    paused.pause();
    p.wait(6000);
    p.push(at(1));
    assert.equal(m.paused, false);
    assert.equal(paused.play(), false);
    m.pause();
    assert.equal(m.play(), false);
  });

  test(`Play on a paused video chooses it, not the next one in its player (${kind})`, () => {
    const p = page(navigationApi);
    const m = p.video("a");
    p.press(at(1));
    assert.equal(m.play(), true);
    m.pause();
    p.press();
    assert.equal(m.play(), true);
    m.load("b");
    assert.equal(m.play(), true);
    p.push(at(1));
    p.push(at(2));
    assert.equal(m.paused, true);
  });

  test(`a player that gets its source after Play keeps what somebody chose (${kind})`, () => {
    const p = page(navigationApi);
    const m = p.video("");
    p.press();
    assert.equal(m.play(), true);
    m.load("a");
    assert.equal(m.play(), true);
    p.push(at(1));
    p.push(at(2));
    assert.equal(m.paused, false);
  });

  test(`a video somebody chose resumes from another of its sources, and the next one still waits (${kind})`, () => {
    for (const before of ["missing", ""]) {
      const p = page(navigationApi);
      const m = p.video(before);
      p.press();
      assert.equal(m.play(), true);
      m.fallBackTo("a");
      p.push(at(1));
      p.push(at(2));
      m.pause();
      assert.equal(m.play(), true, `"${before}"`);
      m.load("b");
      m.fallBackTo("c");
      assert.equal(m.play(), false);
    }
  });

  test(`a video in a shadow root waits like one in the page (${kind})`, () => {
    const p = page(navigationApi);
    const m = p.video("a", p.shadowRoot());
    p.press(at(1));
    p.push(at(1));
    assert.equal(m.play(), false);
    p.press();
    assert.equal(m.play(), true);
    p.wait(60_000);
    p.push(at(2));
    assert.equal(m.paused, false);
    m.load("b");
    assert.equal(m.play(), false);
  });

  test(`a link in a closed shadow root is a link, not a click on Play (${kind})`, () => {
    const p = page(navigationApi);
    const root = p.shadowRoot();
    const m = p.video("a", root);
    p.pressInClosedRoot(root, at(1));
    p.push(at(1));
    assert.equal(m.play(), false);
  });

  test(`whichever script runs first, shadow roots are covered and a page can't reach a closed one (${kind})`, () => {
    for (const ruleFirst of [true, false]) {
      const p = page(navigationApi, ruleFirst);
      const told = [];
      for (const type of ["ardia:shadow-line", "ardia:shadow-probe", "ardia:shadow-root"]) p.document.addEventListener(type, (e) => told.push(e));
      p.document.dispatchEvent({ type: "ardia:shadow-ask" });
      const [watched, closed] = [p.shadowRoot(), p.shadowRoot()];
      const m = p.video("a", closed);
      p.press(at(1));
      p.push(at(1));
      assert.equal(m.play(), false);
      assert.deepEqual(told, []);
      assert.notEqual(watched.added[0], closed.added[0], "an element seen in one root never enters another");
    }
  });

  test(`a press the page used up before it reached a shadow root doesn't count again there (${kind})`, () => {
    for (const href of [null, at(3)]) {
      const p = page(navigationApi);
      const root = p.shadowRoot();
      p.pressInClosedRoot(root, href, () => [1, 2].forEach((id) => p.push(at(id))));
      assert.equal(p.video("a").play(), false);
      assert.equal(p.video("b", root).play(), false);
      p.pressInClosedRoot(root);
      assert.equal(p.video("c").play(), true);
    }
  });

  test(`a page sending a click on again can't turn Ardia's own Play into a link (${kind})`, () => {
    for (const again of [{ isTrusted: false }, { isTrusted: true }]) {
      const p = page(navigationApi);
      p.pressInClosedRoot(p.shadowRoot(), at(1), (event) => {
        p.askFromArdia();
        Object.assign(event, again);
      });
      p.push(at(1));
      assert.equal(p.video("a").play(), true);
    }
    const p = page(navigationApi);
    p.pressInClosedRoot(p.shadowRoot(), at(1), (event) => (event.isTrusted = false));
    p.push(at(1));
    assert.equal(p.video("a").play(), true, "only a real click says it was a link");
  });

  test(`a video that moved into a frame is left to the frame, and waits again once it is back (${kind})`, () => {
    for (const inRoot of [true, false]) {
      const p = page(navigationApi);
      const root = p.shadowRoot();
      const m = p.video("a", inRoot ? root : undefined);
      p.press();
      assert.equal(m.play(), true);
      m.ownerDocument = {};
      m.pause();
      p.pressInFrame(root);
      p.push(at(1));
      p.push(at(2));
      assert.equal(m.play(), true, "Play in the frame starts it");
      p.push(at(3));
      assert.equal(m.paused, false);
      m.pause();
      m.ownerDocument = p.document;
      assert.equal(m.play(), false);
    }
  });

  test(`a press in a shadow root that moved into a frame doesn't count for the page (${kind})`, () => {
    const p = page(navigationApi);
    const root = p.shadowRoot();
    p.pressInFrame(root);
    assert.equal(p.video("a").play(), false);
    p.press();
    p.push(at(1));
    p.push(at(2));
    p.pressInFrame(root);
    assert.equal(p.video("b").play(), false);
  });

  test(`a chosen player that gets its next video outside its shadow root waits when it comes back (${kind})`, () => {
    const p = page(navigationApi);
    const root = p.shadowRoot();
    const m = p.video("a", root);
    p.press();
    assert.equal(m.play(), true);
    p.wait(60_000);
    m.home = null;
    m.load("b");
    m.home = root;
    m.fallBackTo("c");
    p.push(at(1));
    assert.equal(m.play(), false);
  });

  test(`a video the page pauses and resumes counts from its first start (${kind})`, () => {
    const p = page(navigationApi);
    const m = p.video("a");
    p.press();
    assert.equal(m.play(), true);
    p.wait(60_000);
    m.pause();
    assert.equal(m.play(), true);
    p.push(at(1));
    assert.equal(m.paused, false);
  });

  test(`a stream somebody started resumes after the address changed, and another stream waits (${kind})`, () => {
    const p = page(navigationApi);
    const m = p.video("");
    m.srcObject = { stream: 1 };
    p.press();
    assert.equal(m.play(), true);
    p.wait(60_000);
    p.push(at(1));
    m.pause();
    assert.equal(m.play(), true);
    m.pause();
    m.srcObject = { stream: 2 };
    assert.equal(m.play(), false);
  });

  test(`a video its link opens stops when the page replaces its address with another page's (${kind})`, () => {
    const p = page(navigationApi);
    const m = p.video("a");
    p.press(`${HOME}clip/1`);
    assert.equal(m.play(), true);
    p.wait(1000);
    p.replace(`${HOME}clip/1`);
    assert.equal(m.paused, true);
  });

  test(`replacing the address with another video's ends a click, a place in the same video doesn't (${kind})`, () => {
    const plays = (from, to) => {
      const p = page(navigationApi);
      p.push(`${HOME}${from}`);
      p.press();
      p.wait(60_000);
      p.replace(`${HOME}${to}`);
      return p.video("a").play();
    };
    for (const [from, to] of [["watch?v=1", "watch?v=2"], ["watch?v=1", "watch"], ["watch", "watch?v=1"], ["watch?v=1", "watch?v=1&list=2"], ["watch?v=1&v=2", "watch?v=2&v=1"]]) assert.equal(plays(from, to), false, `${from} to ${to}`);
    for (const [from, to] of [["watch?v=1&pp=x", "watch?v=1"], ["watch?v=1", "watch?t=30&v=1&start=2&time_continue=3"], ["watch?v=1&si=x&feature=share&utm_source=y", "watch?v=1"], ["watch?v=1&list=2", "watch?list=2&v=1"]]) assert.equal(plays(from, to), true, `${from} to ${to}`);
  });

  test(`a small change of the address keeps a click (${kind})`, () => {
    const p = page(navigationApi);
    p.press();
    p.wait(60_000);
    p.replace(`${HOME}?t=30`);
    p.push(`${HOME}?t=30#comments`);
    assert.equal(p.video("a").play(), true);
  });

  test(`Escape and Command shortcuts don't count, Enter on a link opens it, Ardia's own Play counts (${kind})`, () => {
    const p = page(navigationApi);
    p.press(null, "keydown", "Escape");
    assert.equal(p.video("a").play(), false);
    p.press(at(1), "keydown", "Enter");
    p.push(at(1));
    assert.equal(p.video("b").play(), false);
    p.askFromArdia();
    assert.equal(p.video("c").play(), true);
  });
}

const pageWithPlayers = (navigationApi, inRoot) => {
  const p = page(navigationApi);
  const root = p.shadowRoot();
  let count = 0;
  return {
    ...p,
    root,
    count: () => ++count,
    pressing: (href) => (inRoot ? p.pressInClosedRoot(root, href) : p.press(href)),
    players: [p.video("0-0"), p.video("1-0", root)],
  };
};

const LIFESPAN = 5000;
const clone = (state) => ({ ...state, players: state.players.map(({ grant, playing }) => ({ grant: grant && { ...grant }, playing })) });
const start = () => ({ asked: false, link: false, moved: false, pressed: 2 * LIFESPAN, choice: null, players: [0, 1].map(() => ({ grant: null, playing: false })) });
const settled = (state) => {
  if (!state.asked) Object.assign(state, { link: false, moved: true });
  if (!state.asked || state.link || state.pressed >= LIFESPAN) state.choice = null;
  for (const { grant } of state.players) if (grant?.chosen) Object.assign(grant, { age: 0, over: false });
  return JSON.stringify(state);
};
const moves = (state) => {
  if (!state.link && state.pressed < LIFESPAN && !state.moved) state.moved = true;
  else {
    state.asked = false;
    for (const one of state.players) {
      if (one.playing && !one.grant.chosen && one.grant.age <= Math.min(state.pressed, LIFESPAN)) one.playing = false;
      if (one.grant && !one.grant.chosen) one.grant.over = true;
    }
  }
};
const STEPS = {
  press: (p, state) => (p.pressing(), Object.assign(state, { asked: true, link: false, moved: false, pressed: 0, choice: null })),
  link: (p, state) => (p.pressing(`${HOME}other`), Object.assign(state, { asked: true, link: true, moved: false, pressed: 0, choice: null })),
  "press in a frame": (p) => p.pressInFrame(p.root),
  "press used up on its way to the root": (p, state) => {
    p.pressInClosedRoot(p.root, null, () => [0, 1].forEach(() => p.push(at(p.count()))));
    Object.assign(state, { asked: true, link: false, moved: false, pressed: 0, choice: null });
    moves(state);
    moves(state);
  },
  push: (p, state) => (p.push(at(p.count())), moves(state)),
  back: (p, state) => (p.back(at(p.count())), moves(state)),
  "replace page": (p, state) => (p.replace(`${HOME}clip/${p.count()}`), moves(state)),
  "replace video": (p, state) => (p.replace(at(p.count())), moves(state)),
  "replace time": (p) => p.replace(`${p.address().split(/[?&]t=/)[0]}${/\?(?!t=)/.test(p.address()) ? "&" : "?"}t=${p.count()}`),
  wait: (p, state) => {
    p.wait(LIFESPAN);
    state.pressed = Math.min(state.pressed + LIFESPAN, 2 * LIFESPAN);
    for (const { grant } of state.players) if (grant) grant.age = Math.min(grant.age + LIFESPAN, 2 * LIFESPAN);
  },
  ...Object.fromEntries([0, 1].flatMap((n) => [
    [`play ${n}`, (p, state) => {
      p.players[n].play();
      const one = state.players[n];
      if (one.playing) return;
      const kept = one.grant && !one.grant.over;
      if (!state.asked && !kept) return;
      const chosen = state.asked && !state.link && state.pressed < LIFESPAN && (state.choice === null || state.choice === `${n}`);
      if (chosen) state.choice = `${n}`;
      one.grant = { chosen: chosen || !!(kept && one.grant.chosen), age: kept ? one.grant.age : 0, over: false };
      one.playing = true;
    }],
    [`pause ${n}`, (p, state) => (p.players[n].pause(), (state.players[n].playing = false))],
    [`next ${n}`, (p, state) => {
      p.players[n].load(`${n}-${p.count()}`);
      if (state.choice === `${n}`) state.choice = "gone";
      Object.assign(state.players[n], { grant: null, playing: false });
    }],
    [`source ${n}`, (p, state) => {
      p.players[n].fallBackTo(`${n}-${p.count()}`);
      if (state.players[n].grant) state.players[n].grant.fellBack = true;
    }],
  ])),
};

test("without the Navigation API, another video's address counts even when the page goes around the wrapper", () => {
  const p = page(false);
  p.push(at(1));
  p.press();
  p.wait(60_000);
  p.goAround(at(2));
  assert.equal(p.video("a").play(), false);
});

test("every reachable state with a player in the page and one in a shadow root follows the rule, with and without the Navigation API, pressed on the page and in the root", () => {
  const seen = new Map([[settled(start()), { state: start(), path: [] }]]);
  for (const { state, path } of seen.values()) {
    for (const step of Object.keys(STEPS)) {
      const next = clone(state);
      for (const [navigationApi, inRoot] of [[true, false], [false, false], [true, true], [false, true]]) {
        const p = pageWithPlayers(navigationApi, inRoot);
        const replayed = start();
        for (const earlier of path) STEPS[earlier](p, replayed);
        STEPS[step](p, navigationApi && !inRoot ? next : clone(state));
        const follows = p.players.every((m, n) => m.paused !== next.players[n].playing);
        if (!follows) assert.deepEqual(p.players.map((m) => !m.paused), next.players.map((one) => one.playing), `${[...path, step].join(", ")} (${navigationApi}, ${inRoot})`);
      }
      const key = settled(next);
      if (!seen.has(key)) seen.set(key, { state: next, path: [...path, step] });
    }
  }
  assert.equal(seen.size, 6294);
});
