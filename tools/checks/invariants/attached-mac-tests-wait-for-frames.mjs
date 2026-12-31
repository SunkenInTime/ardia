import assert from "node:assert/strict";
import { test } from "node:test";
import { read, rust, rustFns, withoutComments } from "../../../scripts/lib/gpui-source.mjs";

const attached = "third_party/gpui/gpui_platform/tests/attached_macos.rs";
const helpers = ["drawn", "run_main_queue_until", "drain_window_teardown"];
const timedFade = "own_window_fades_a_material_and_its_content_as_one_layer";
const drawsWhenOneIsReady = /\bwait_for_drawable\(|\btarget_presented_at\.is_none\(\)\s*\{\s*return\b/;

const drawsUnready = (body) => {
  const pieces = body.split(/\.draw\(/);
  return pieces.slice(0, -1).some((before) => /\blet drew = \w+$/.test(before) && !drawsWhenOneIsReady.test(before));
};

const guesses = (body) => [
  [/\n\s*\w+\.draw\(&?\w+\)\s*\}/, "return a draw's result through drawn()"],
  [{ test: drawsUnready }, "keep a draw's result from drawn(), or wait_for_drawable() first"],
  [/\bassert!\(\s*\w+\.draw_first_frame\(/, "assert a first frame through first_frame_drawn()"],
  [/\brun_main_queue\([\d.]+\);\s*assert!\(\s*[a-z]/, "wait for what the assert expects with run_main_queue_until(), not a fixed time"],
  [/\.activate\(\);\s*pump\([\d.]+\)/, "wait for the queued activation to run before a fixed pause"],
  [/\bwhile\b[^{;]*\b(?:pending|deferred_presents_pending)\b[^{;]*\{\s*run_main_queue\(/, "wait for submitted frames with wait_for_presents()"],
].flatMap(([pattern, advice]) => (pattern.test(body) ? [advice] : []));

test("attached macOS tests wait for their frame and its drawable, never for a guessed time (#18502)", () => {
  for (const path of [attached, ...rust("third_party/gpui/gpui_platform/tests/macos"), ...rust("third_party/gpui/gpui_macos/tests")]) {
    const found = rustFns(withoutComments(read(path)))
      .filter(({ name }) => path !== attached || ![...helpers, timedFade].includes(name))
      .flatMap(({ name, body }) => guesses(body).map((advice) => `${name}: ${advice}`));
    assert.deepEqual(found, [], `${path}: a busy Mac presents later than any fixed wait, and draws nothing or a fade without its layer when no drawable came`);
  }
});

test("the guessed-time check knows each pattern", () => {
  for (const body of [
    "{\n scene.finish();\n window.draw(&scene)\n }",
    "{ if options.target_presented_at.is_some() { let drew = window.draw(&scene); } }",
    "{ let drew = window.draw(&scene); wait_for_drawable(&*window); }",
    "{ wait_for_drawable(&*window); let drew = window.draw(&scene); let drew = window.draw(&scene); }",
    "{ assert!(window.draw_first_frame(&scene)); }",
    "{ stall.release(); run_main_queue(0.3);\n assert!(\n shows_layer(), \"\"); }",
    "{ while pending() > 0 && Instant::now() < deadline { run_main_queue(0.02); } }",
    "{ window.activate();\n pump(0.3);\n take_asked() }",
  ]) assert.equal(guesses(body).length, 1, body);
  for (const body of [
    "{ drawn(&*window, &scene)\n }",
    "{ if options.target_presented_at.is_none() { return; } let drew = window.draw(&scene); }",
    "{ wait_for_presents(&*window);\n assert!(shows_layer()); run_main_queue(0.3);\n assert!(!shown); }",
    "{ window.activate(); while !activated.get() { pump(0.05); } pump(0.3); }",
    "{ wait_for_drawable(&*window); let started = Instant::now(); let drew = window.draw(&scene); }",
  ]) assert.deepEqual(guesses(body), [], body);
});
