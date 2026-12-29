import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import vm from "node:vm";

const source = readFileSync(new URL("../src/main/java/com/ardia/browser/PageScripts.kt", import.meta.url), "utf8");
const marker = 'val allowPinchZoom: String = """';
const start = source.indexOf(marker) + marker.length;
const end = source.indexOf('"""', start);
const script = source.slice(start, end).trim();

function createMeta(name, content) {
  const attrs = new Map();
  if (name !== null) attrs.set("name", name);
  if (content !== null) attrs.set("content", content);
  let writes = 0;
  return {
    nodeType: 1,
    tagName: "META",
    getAttribute(key) {
      return attrs.has(key) ? attrs.get(key) : null;
    },
    setAttribute(key, value) {
      writes += 1;
      attrs.set(key, String(value));
    },
    get writes() {
      return writes;
    },
  };
}

function runPage({ metas = [], readyState = "complete", isSubframe = false } = {}) {
  const observers = [];
  const listeners = new Map();
  class MutationObserver {
    constructor(callback) {
      this.callback = callback;
      this.target = null;
      this.options = null;
      observers.push(this);
    }
    observe(target, options) {
      this.target = target;
      this.options = options;
    }
  }
  const document = {
    readyState,
    getElementsByTagName(tag) {
      return tag.toLowerCase() === "meta" ? metas : [];
    },
    addEventListener(name, handler) {
      listeners.set(name, handler);
    },
  };
  const window = {};
  window.top = isSubframe ? {} : window;
  vm.runInNewContext(script, { window, document, MutationObserver });
  return {
    window,
    document,
    observers,
    emit(records) {
      for (const observer of observers) observer.callback(records);
    },
    domContentLoaded() {
      const handler = listeners.get("DOMContentLoaded");
      if (handler) handler();
    },
  };
}

test("removes user-scalable=no, user-scalable=0, and user-scalable=false", () => {
  for (const directive of ["user-scalable=no", "user-scalable=NO", "user-scalable=0", "user-scalable=0.0", "user-scalable=false", "user-scalable = no"]) {
    const meta = createMeta("viewport", `width=device-width, initial-scale=1, ${directive}`);
    runPage({ metas: [meta] });
    assert.equal(meta.getAttribute("content"), "width=device-width, initial-scale=1", directive);
  }
});

test("removes restrictive maximum-scale=1 and maximum-scale=1.0", () => {
  for (const directive of ["maximum-scale=1", "maximum-scale=1.0", "maximum-scale=0.5", "maximum-scale=0", "Maximum-Scale=1.0"]) {
    const meta = createMeta("viewport", `width=device-width, initial-scale=1, ${directive}`);
    runPage({ metas: [meta] });
    assert.equal(meta.getAttribute("content"), "width=device-width, initial-scale=1", directive);
  }
});

test("removes maximum-scale that pins zoom to a higher initial-scale", () => {
  const meta = createMeta("viewport", "width=device-width, initial-scale=2, maximum-scale=2");
  runPage({ metas: [meta] });
  assert.equal(meta.getAttribute("content"), "width=device-width, initial-scale=2");
});

test("handles semicolon and whitespace separators and combined restrictions", () => {
  const semi = createMeta("viewport", "width=device-width; initial-scale=1; maximum-scale=1.0; user-scalable=no");
  const space = createMeta("viewport", "width=device-width initial-scale=1 user-scalable=0 maximum-scale=1");
  runPage({ metas: [semi, space] });
  assert.equal(semi.getAttribute("content"), "width=device-width, initial-scale=1");
  assert.equal(space.getAttribute("content"), "width=device-width, initial-scale=1");
});

test("clears content when viewport only contains a zoom restriction", () => {
  const meta = createMeta("viewport", "user-scalable=no");
  runPage({ metas: [meta] });
  assert.equal(meta.getAttribute("content"), "");
});

test("preserves width=device-width, initial-scale=1, viewport-fit=cover, and higher maximum-scale without writing", () => {
  const cases = [
    "width=device-width, initial-scale=1, viewport-fit=cover",
    "width=device-width, initial-scale=1, viewport-fit=cover, maximum-scale=5",
    "width=device-width, initial-scale=1, user-scalable=yes, maximum-scale=3",
    "width=980, initial-scale=0.4000",
  ];
  for (const content of cases) {
    const meta = createMeta("viewport", content);
    runPage({ metas: [meta] });
    assert.equal(meta.getAttribute("content"), content, content);
    assert.equal(meta.writes, 0, `expected no rewrite for ${content}`);
  }
});

test("unlocks dynamically added and mutated viewport meta tags via MutationObserver", () => {
  const page = runPage({ metas: [] });
  assert.equal(page.observers.length, 1);

  const added = createMeta("viewport", "width=device-width, initial-scale=1, user-scalable=no");
  page.emit([{ type: "childList", addedNodes: [added] }]);
  assert.equal(added.getAttribute("content"), "width=device-width, initial-scale=1");

  const wrappedMeta = createMeta("viewport", "width=device-width, maximum-scale=1.0");
  const head = {
    nodeType: 1,
    tagName: "HEAD",
    getAttribute: () => null,
    getElementsByTagName: (tag) => (tag.toLowerCase() === "meta" ? [wrappedMeta] : []),
  };
  page.emit([{ type: "childList", addedNodes: [head] }]);
  assert.equal(wrappedMeta.getAttribute("content"), "width=device-width");

  added.setAttribute("content", "width=device-width, initial-scale=1, maximum-scale=1, user-scalable=0");
  page.emit([{ type: "attributes", target: added }]);
  assert.equal(added.getAttribute("content"), "width=device-width, initial-scale=1");

  const renamed = createMeta("description", "user-scalable=no");
  page.emit([{ type: "childList", addedNodes: [renamed] }]);
  assert.equal(renamed.getAttribute("content"), "user-scalable=no");
  renamed.setAttribute("name", "viewport");
  page.emit([{ type: "attributes", target: renamed }]);
  assert.equal(renamed.getAttribute("content"), "");
});

test("rescans on DOMContentLoaded when injected while loading", () => {
  const metas = [];
  const page = runPage({ metas, readyState: "loading" });
  const late = createMeta("viewport", "width=device-width, initial-scale=1, user-scalable=no");
  metas.push(late);
  page.domContentLoaded();
  assert.equal(late.getAttribute("content"), "width=device-width, initial-scale=1");
});

test("does nothing inside subframes", () => {
  const meta = createMeta("viewport", "width=device-width, user-scalable=no");
  const page = runPage({ metas: [meta], isSubframe: true });
  assert.equal(page.observers.length, 0);
  assert.equal(meta.getAttribute("content"), "width=device-width, user-scalable=no");
});
