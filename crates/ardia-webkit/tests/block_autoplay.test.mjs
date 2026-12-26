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
const NAMES = ["window", "location", "document", "history", "History", "EventTarget", "Event", "HTMLAnchorElement", "addEventListener", "Date"];
const inPage = (code) => {
  const run = new Function(...NAMES, code);
  return (box) => run(...NAMES.map((name) => box[name]));
};
const tellPushes = inPage(pushed);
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

const page = (navigationApi) => {
  let time = 0;
  const heard = {};
  const target = () => ({
    addEventListener: (type, run) => (heard[type] ??= []).push(run),
  });
  const emit = (type, event = {}) => (heard[type] ?? []).forEach((run) => run({ type, isTrusted: true, ...event }));
  class HTMLAnchorElement {
    constructor(href) {
      this.href = href;
    }
  }
  class EventTarget {
    dispatchEvent(event) {
      emit(event.type);
    }
  }
  class History {
    pushState(_, __, url) {
      location.href = url;
    }
    replaceState(_, __, url) {
      location.href = url;
    }
  }
  const location = { href: HOME };
  const history = new History();
  const document = Object.assign(new EventTarget(), target());
  const window = { ...target(), location, document };
  if (navigationApi) window.navigation = target();
  const box = { window, location, document, history, History, EventTarget, Event: class { constructor(type) { this.type = type; } }, HTMLAnchorElement, addEventListener: window.addEventListener, Date: { now: () => time } };
  if (!navigationApi) tellPushes(box);
  const { on, askedPlay } = theRule(box);
  on.blockAutoplay();
  const { heard: hears, ask } = askedPlay();
  const video = (src) => {
    const m = { currentSrc: src, paused: true };
    m.pause = () => {
      if (m.paused) return;
      m.paused = true;
      hears({ type: "pause", target: m, isTrusted: true });
    };
    m.play = () => {
      if (!m.paused) return !m.paused;
      m.paused = false;
      hears({ type: "play", target: m, isTrusted: true });
      return !m.paused;
    };
    m.load = (next) => {
      m.paused = true;
      m.currentSrc = next;
      hears({ type: "emptied", target: m, isTrusted: true });
    };
    return m;
  };
  return {
    video,
    address: () => location.href,
    askFromArdia: ask,
    goAround: (url) => (location.href = url),
    wait: (ms) => (time += ms),
    press: (href, type = "pointerdown", key) => emit(type, { key, composedPath: () => (href ? [{}, new HTMLAnchorElement(href)] : [{}]) }),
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

const LIFESPAN = 5000;
const clone = (state) => structuredClone(state);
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
  press: (p, state) => (p.press(), Object.assign(state, { asked: true, link: false, moved: false, pressed: 0, choice: null })),
  link: (p, state) => (p.press(`${HOME}other`), Object.assign(state, { asked: true, link: true, moved: false, pressed: 0, choice: null })),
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

test("every reachable state with two players follows the rule, with and without the Navigation API", () => {
  const seen = new Map([[settled(start()), { state: start(), path: [] }]]);
  for (const { state, path } of seen.values()) {
    for (const step of Object.keys(STEPS)) {
      const next = clone(state);
      for (const navigationApi of [true, false]) {
        const p = page(navigationApi);
        let count = 0;
        p.count = () => ++count;
        p.players = [p.video("0-0"), p.video("1-0")];
        for (const earlier of path) STEPS[earlier](p, clone(start()));
        STEPS[step](p, navigationApi ? next : clone(state));
        assert.deepEqual(p.players.map((m) => !m.paused), next.players.map((one) => one.playing), `${[...path, step].join(", ")} (${navigationApi})`);
      }
      const key = settled(next);
      if (!seen.has(key)) seen.set(key, { state: next, path: [...path, step] });
    }
  }
  assert.equal(seen.size, 1735);
});
