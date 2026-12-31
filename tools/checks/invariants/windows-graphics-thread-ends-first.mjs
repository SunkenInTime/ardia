import assert from "node:assert/strict";
import { test } from "node:test";
import { functionBody, production, read, rust } from "../../../scripts/lib/gpui-source.mjs";

const windows = "third_party/gpui/gpui_windows/src";
const threads = {
  "dialog.rs": ["the dialog's owner waits for its answer"],
  "dispatcher.rs": ["real-time audio, which its caller ends"],
  "fast/drop_target_helper.rs": ["the platform waits for it"],
  "fast/early_devices.rs": ["joined when Early is dropped"],
  "platform.rs": ["the VSync thread stops with its platform, and a join would deadlock its window messages"],
};

test("the Windows threads that a process must not stop halfway end before their platform does (#18464)", () => {
  const early = production(read(`${windows}/fast/early_devices.rs`));
  assert.match(early, /impl<T> Drop for Early<T> \{\s*fn drop\(&mut self\) \{[^}]*self\.let_go\(\);[^}]*\.join\(\)/);
  assert.doesNotMatch(early, /mem::forget|ManuallyDrop/);
  const platform = production(read(`${windows}/platform.rs`));
  const teardown = platform.slice(platform.indexOf("impl Drop for WindowsPlatform {"));
  const joined = teardown.indexOf("drop(self.early_devices.borrow_mut().take());");
  const destroyed = teardown.indexOf("DestroyWindow(self.handle)");
  assert.ok(joined > 0 && joined < destroyed, "the platform waits for the thread first");
  const prewarmed = teardown.indexOf("helper.finish_prewarm();");
  assert.ok(prewarmed > 0 && prewarmed < destroyed, "the platform waits for the drag and drop thread (#18491)");
  const dragDrop = production(read(`${windows}/fast/drop_target_helper.rs`));
  assert.match(dragDrop, /helper\.prewarm\.set\(spawn_com_server_prewarm\(\)\);/);
  assert.match(functionBody(dragDrop, "finish_prewarm"), /self\.prewarm\.take\(\)[^}]*prewarm\.join\(\)/);
  assert.match(functionBody(platform, "connect_initially"), /early\.let_go\(\)/, "a start without windows waits for nothing");
});

test("every thread that Windows GPUI starts says how it ends", () => {
  const starts = rust(windows).flatMap((path) => {
    const code = production(read(path));
    assert.doesNotMatch(code, /\bthread::(?:\{[^;]*\b(?:spawn|Builder)\b|(?:spawn|Builder)\s*(?:;|,|\}|as\b)|\*)/, `${path} starts threads as thread::spawn or thread::Builder::new, so that they are counted`);
    const found = code.match(/\bthread::(?:spawn\b|Builder::new\b)/g) ?? [];
    return found.length ? [[path.slice(windows.length + 1), found.length]] : [];
  });
  const listed = Object.entries(threads).map(([path, ends]) => [path, ends.length]);
  assert.deepEqual(starts, listed, "a thread that is still in a driver or in COM when the process ends can crash or hang it (#18464, #18491)");
});
