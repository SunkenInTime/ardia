import assert from "node:assert/strict";
import { test } from "node:test";
import { app, functionBody, matches, production, read, rust } from "../../../scripts/lib/gpui-source.mjs";

function checkPopoversLoadOffMain(source) {
  const loader = production(source(`${app}/native_popover.rs`)).split("\nmod swift {")[1].split("\n}\n")[0];
  assert.equal(matches(loader, /(libc::dlopen)\(/g).length, 1, "one place loads the library");
  assert.match(functionBody(loader, "open"), /libc::dlopen\(/);
  assert.equal(matches(loader, /\b(open)\b/g).length, 2, "only the declaration and the worker refer to open");
  assert.match(functionBody(loader, "load_in_background"), /counted::thread_under\(\s*"[^"]+",\s*[\w:]+\(\),\s*\|\| \{\s*API\.get_or_init\(open\);\s*\},\s*\)/, "and it does so on a worker");
  for (const name of ["prepare", "available", "loaded", "show", "update", "close"]) {
    assert.doesNotMatch(functionBody(loader, name), /wait|get_or_init|open\)/, `${name} runs on the main thread, so it never waits for the load`);
  }
  const waiting = rust("crates").filter((path) => /\bdownloads_(?:panel_size|open_work)\b/.test(production(source(path))));
  assert.deepEqual(waiting, [`${app}/native_popover.rs`], "only the test harness waits for the library, never the app");
  assert.match(functionBody(production(source(`${app}/coordinator/launch.rs`)), "boot_session"), /after_first_windows\(\|app\| \{\s*ui::host::UiHost::prepare_native_popovers\(app\);\s*\}\)/, "the load starts after the first window");
}

test("the native popovers load on a worker after the first window, never while drawing (#13769)", () => {
  checkPopoversLoadOffMain(read);
  for (const [path, now, back] of [
    [`${app}/native_popover.rs`, "        loaded().is_some()", "        open().is_some()"],
    [`${app}/native_popover.rs`, "        load_in_background();\n        loaded().is_some()", "        API.get_or_init(open).is_some()"],
    [`${app}/native_popover.rs`, "        let api = loaded()?;", "        let api = wait_until_loaded()?;"],
    [`${app}/native_popover.rs`, "        API.get().is_none_or(Option::is_some)", "        wait_until_loaded().is_some()"],
    [`${app}/coordinator/launch.rs`, "ui::host::UiHost::prepare_native_popovers(app);", ""],
  ]) {
    assert.ok(read(path).includes(now), `${path}: ${now}`);
    assert.throws(() => checkPopoversLoadOffMain((asked) => asked === path ? read(asked).replace(now, back) : read(asked)), assert.AssertionError, now);
  }
});
