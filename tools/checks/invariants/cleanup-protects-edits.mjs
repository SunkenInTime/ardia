import assert from "node:assert/strict";
import { test } from "node:test";
import { app, production, read, rust, rustFns, sync, ui } from "../../../scripts/lib/gpui-source.mjs";

test("every clean-up protects edits in both WebKit and Chromium (#15863, #18915)", () => {
  const cleanUps = {};
  for (const path of [...rust(app), ...rust(ui), ...rust(sync)]) {
    const built = production(read(path)).match(/\bAction::CleanUpTabs\s*\{(?!\s*\.\.)/g);
    if (built) cleanUps[path] = built.length;
  }
  assert.deepEqual(cleanUps, { [`${app}/auto_clean_up.rs`]: 1, [`${ui}/sidebar/clean_up_upsell.rs`]: 1 },
    "clean up through clean_up_upsell::clean_up_now, which leaves Chromium tabs open that hold typed text, the answer to a sent form or a running download; leave warnings are #16032");
  const body = (path, name) => rustFns(production(read(path))).find((fn) => fn.name === name)?.body ?? "";
  assert.match(body(`${ui}/sidebar/clean_up_upsell.rs`, "clean_up_now"), /host\.tabs_safe_to_clean_up\([\s\S]*Action::CleanUpTabs/);
  assert.match(body(`${app}/coordinator/ui_host.rs`, "tabs_safe_to_clean_up"), /self\.without_unsaved_work\(tabs\)/);
  assert.match(body(`${app}/auto_clean_up.rs`, "sweep"), /safe_to_close\([\s\S]*self\.clean_up_window\(/);
  assert.match(body(`${app}/tab_lifecycle/unsaved_work.rs`, "without_unsaved_work"),
    /tabs\.retain\(\|tab\| self\.webkit_page_holds\(&live_page_of\(&state, tab\)\)\.is_none\(\)\);[\s\S]*self\.engine\(/,
    "check the live WebKit page for edits even when Chromium is unavailable");
  assert.match(body(`${app}/webkit/tabs/sleep.rs`, "webkit_kept_by"), /self\.webkit_page_holds\(&listed\.id\)/,
    "menu sleep and cleanup must honor the same WebKit page protection");
});
