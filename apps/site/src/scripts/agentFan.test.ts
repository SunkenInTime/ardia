import assert from "node:assert/strict";
import { test } from "node:test";

test("reduced motion releases the front card on close, including during a closing spring", async (t) => {
  const calm = Object.assign(new EventTarget(), { matches: true });
  const children = [0, 40].map(offsetLeft => ({
    offsetLeft, offsetWidth: 48,
    dataset: {} as { front?: string },
    style: { removeProperty() {} },
    querySelector: () => null,
    toggleAttribute(_: string, front: boolean) {
      if (front) this.dataset.front = "";
      else delete this.dataset.front;
    },
  }));
  const attrs = new Set<string>();
  const fan = Object.assign(new EventTarget(), {
    children,
    getBoundingClientRect: () => ({ left: 0 }),
    hasAttribute: (key: string) => attrs.has(key),
    setAttribute: (key: string) => attrs.add(key),
    removeAttribute: (key: string) => attrs.delete(key),
  });
  const globals = {
    document: Object.assign(new EventTarget(), { querySelector: () => fan }),
    matchMedia: () => calm,
    requestAnimationFrame: () => 1,
    cancelAnimationFrame() {},
  };
  Object.assign(globalThis, globals);
  t.after(() => {
    for (const key of Object.keys(globals)) Reflect.deleteProperty(globalThis, key);
  });
  await import("./agentFan.ts");

  for (const reduceAt of ["open", "closing", "initial"]) {
    calm.matches = reduceAt === "initial";
    fan.dispatchEvent(Object.assign(new Event("pointermove"), { clientX: 24 }));
    const reduce = () => {
      calm.matches = true;
      calm.dispatchEvent(new Event("change"));
    };
    if (reduceAt === "open") reduce();
    assert.equal(children[0].dataset.front, "");
    fan.dispatchEvent(Object.assign(new Event("pointerleave"), { pointerType: "mouse" }));
    if (reduceAt === "closing") {
      assert.equal(children[0].dataset.front, "");
      reduce();
    }
    assert.equal(children[0].dataset.front, undefined, reduceAt);
  }
});
