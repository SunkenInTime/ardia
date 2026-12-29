import assert from "node:assert/strict";
import { test } from "node:test";

test("reducing motion settles the latest FAQ selection even after reversals and late finishes", async (t) => {
  const motion = Object.assign(new EventTarget(), { matches: false });
  const navigation = new EventTarget();
  const location = { hash: "" };
  const animations = new Set<{ onfinish: (() => void) | null }>();
  function animate() {
    const animation = { onfinish: null, cancel: () => animations.delete(animation) };
    animations.add(animation);
    return animation;
  }
  const items = ["first", "install"].map(id => ({
    id, open: false, closing: false,
    hasAttribute() { return this.closing; },
    toggleAttribute(_: string, value: boolean) { this.closing = value; },
    removeAttribute() { this.closing = false; },
    scrollIntoView() {},
    querySelector: () => ({
      animate, firstElementChild: { animate }, offsetHeight: 100,
      getBoundingClientRect: () => ({ height: 50 }),
    }),
  }));
  const accordion = Object.assign(new EventTarget(), { querySelectorAll: () => items });
  const globals = {
    document: { querySelectorAll: () => [accordion] },
    matchMedia: () => motion,
    getComputedStyle: () => ({ opacity: "0.5" }),
    location,
    addEventListener: navigation.addEventListener.bind(navigation),
  };
  for (const [key, value] of Object.entries(globals)) {
    const previous = Object.getOwnPropertyDescriptor(globalThis, key);
    Object.defineProperty(globalThis, key, { configurable: true, value });
    t.after(() => {
      if (previous) Object.defineProperty(globalThis, key, previous);
      else Reflect.deleteProperty(globalThis, key);
    });
  }
  await import("./accordion.ts");

  const click = (index: number) => {
    const event = new Event("click", { cancelable: true });
    Object.defineProperty(event, "target", { value: { closest: () => ({ closest: () => items[index] }) } });
    accordion.dispatchEvent(event);
    assert.ok(event.defaultPrevented);
  };
  const reduce = (value: boolean) => {
    motion.matches = value;
    motion.dispatchEvent(new Event("change"));
  };
  const actions = [0, 1, "#install"] as const;
  const sequences = actions.flatMap(a => actions.flatMap(b => actions.map(c => [a, b, c])));
  for (const steps of sequences) {
    reduce(false);
    let selected = -1;
    for (const action of steps) {
      const prior = [...animations].filter(a => a.onfinish);
      if (action === "#install") {
        location.hash = action;
        navigation.dispatchEvent(new Event("hashchange"));
        selected = 1;
      } else {
        click(action);
        selected = selected === action ? -1 : action;
      }
      for (const animation of prior) if (!animations.has(animation)) animation.onfinish?.();
    }
    assert.ok(animations.size > 0);
    const late = [...animations];
    reduce(true);
    assert.equal(animations.size, 0, `animations still running after ${steps}`);
    for (const animation of late) animation.onfinish?.();
    assert.deepEqual(items.map(item => item.open), [selected === 0, selected === 1], `selection after ${steps}`);
    assert.ok(items.every(item => !item.closing));
    if (selected !== -1) click(selected);
    assert.equal(animations.size, 0);
  }
});
