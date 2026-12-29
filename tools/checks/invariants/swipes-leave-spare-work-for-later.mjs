import assert from "node:assert/strict";
import { test } from "node:test";
import { app, functionBody, production, read, ui } from "../../../scripts/lib/gpui-source.mjs";

const mac = "third_party/gpui/gpui_macos/src/window";
const bodyOf = (path, name) => functionBody(production(read(path)), name) ?? assert.fail(`${path} has no function ${name}: name the one that does its work now`);

test("a moving window never draws over a finished frame that is about to show (#18053)", () => {
  const draws = [...production(read(`${mac}/gesture_present.rs`)).matchAll(/(?<!fn )\bdraw\(window_state,/g)];
  assert.equal(draws.length, 2, "only present_for and a live resize draw");
  const present = bodyOf(`${mac}/gesture_present.rs`, "present_for");
  assert.match(present, /turn_for\(asker, lock\.deferred_presents\.has_ready\(\)\)/, "a frame the GPU finished counts before the main queue hears of it");
  assert.match(present, /Turn::Now => draw\(window_state, metal_frames\),\s*Turn::AfterCommit => schedule_immediate\(window_state, metal_frames\)/);
  assert.match(present, /schedule_tick\(window_state, metal_frames\);\s*\}$/, "a frame that waits is still asked for again");
  assert.match(bodyOf(`${mac}/gesture_present.rs`, "present_if_due"), /Asker::BeforeCommit/, "its callers run just before Core Animation commits, so drawing there keeps the finished frame off the screen for a whole draw");
  assert.match(bodyOf(`${mac}/gesture_present.rs`, "schedule_immediate"), /present_for\(&window_state, &metal_frames, Asker::Motion\)/, "the draw put off until after the commit happens instead of being put off again");
  assert.match(bodyOf(`${mac}/gesture_present.rs`, "present_key"), /present_for\(window_state, &frames, Asker::Key\)/, "a typed letter draws at once");
});

test("code that only watches frames is never named as what asked for one (#18053)", () => {
  for (const [path, signature] of [["window/drawn_pages.rs", "fn check("], ["press_telemetry.rs", "pub fn profile_switched(browser: &BrowserWindow,"]]) {
    const code = production(read(`${ui}/${path}`));
    assert.equal(code.split(signature).length, 2, `${path} has one ${signature}`);
    const body = functionBody(code.slice(code.indexOf(signature)), /fn (\w+)/.exec(signature)[1]);
    assert.match(body, /\.watch_next_frame\(/);
    assert.doesNotMatch(body, /\.on_next_frame\(/, `${path}: on_next_frame names its caller in slow-frame reports and hides the real cause`);
  }
});

test("a swipe's switch shows the profile at once and only unseen work waits (#18053)", () => {
  const dispatch = bodyOf(`${app}/coordinator/dispatch.rs`, "dispatch_action");
  assert.match(dispatch, /Some\(window\) => self\.reconcile_for_swipe\(window\),\s*None => self\.reconcile\(\)/);
  assert.match(bodyOf(`${app}/reconcile.rs`, "reconcile"), /self\.release_swipe_tail\(\)/, "any other action finishes what a swipe left");
  assert.doesNotMatch(production(read(`${app}/reconcile/swipe_tail.rs`)), /pager_position\(|with_pager\(/, "the wait only looks at the slide: ending it outside a draw loses its last frame");
  assert.doesNotMatch(bodyOf(`${ui}/sidebar/pager.rs`, "swiping"), /pager_position\(|borrow_mut\(/);
  const settings = bodyOf(`${app}/reconcile.rs`, "apply_tab_settings");
  const [heard, waits] = settings.split(/if swiping && !shown\.contains\(&tab\) \{/);
  assert.match(heard, /engine\.set_muted\(/, "a hidden tab can still be heard, so its mute can't wait");
  assert.ok(waits, "hidden tabs skip the settings nobody can see or hear");
  const reconcile = bodyOf(`${app}/reconcile.rs`, "reconcile_in");
  const [seen, unseen] = reconcile.split(/if !swiping \{/);
  for (const step of ["show_window_tabs", "apply_pages_peeking_other_sites", "tell_open_pages_link_keys"]) assert.ok(seen.includes(`self.${step}(`), step);
  assert.match(seen, /self\.sync_extension_windows\(/, "an extension's shortcut acts on the tab this names, so it can't wait");
  assert.match(unseen, /^\s*self\.apply_unhurried_settings\(&engine\);/);
});
