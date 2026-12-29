import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { stripTypeScriptTypes } from "node:module";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

function clickSection(hash: string, overrides: Partial<MouseEvent> = {}, local = true) {
  const header = readFileSync(new URL("../components/Header.astro", import.meta.url), "utf8");
  const handler = header.match(/bar\.addEventListener\("click", (\(e\) => \{.*?\n  \})\);/s)?.[1];
  assert.ok(handler);
  const calls: string[] = [];
  const location = {
    get hash() { return hash; },
    set hash(id: string) { calls.push(`hash ${id}`); },
    replace: (url: string) => calls.push(`replace ${url}`),
  };
  const section = { id: "speed", scrollIntoView: () => calls.push("scroll") };
  const onClick = runInNewContext(stripTypeScriptTypes(`(${handler})`), {
    location,
    document: { getElementById: (id: string) => local && id === section.id ? section : null },
  });
  onClick({
    button: 0,
    target: { closest: () => ({ href: "/#speed", dataset: { section: "speed" } }) },
    preventDefault: () => calls.push("prevent"),
    ...overrides,
  });
  return calls;
}

test("repeating a header link navigates the local fragment again so Tab starts there (#18042)", () => {
  assert.deepEqual(clickSection("#speed"), ["prevent", "replace #speed"]);
  assert.deepEqual(clickSection("#agents"), ["prevent", "hash speed"]);
});

test("header links leave modified, handled and nonlocal navigation alone", () => {
  for (const event of [{ button: 1 }, { metaKey: true }, { ctrlKey: true }, { altKey: true }, { shiftKey: true }, { defaultPrevented: true }]) {
    assert.deepEqual(clickSection("#speed", event), []);
  }
  assert.deepEqual(clickSection("#speed", {}, false), []);
});
