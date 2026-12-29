import assert from "node:assert/strict";
import { readdirSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { maskLiterals, read, root, withoutComments } from "../lib/gpui-source.mjs";

const submit = "third_party/gpui/gpui_apple/src/metal_renderer/frames_at_exit.rs";
const metal = "third_party/gpui/gpui_apple/src/metal_renderer.rs";
const layerTests = "third_party/gpui/gpui_apple/src/fast/layers/tests.rs";
const glowTests = "crates/ardia-app/src/power_up/tests/glow_timing.rs";
const metalOnly = /^third_party\/gpui\/gpui_(?:apple|macos)\//;
const sources = ["third_party/gpui", "crates"].flatMap((folder) => readdirSync(join(root, folder), { recursive: true })
  .map((path) => `${folder}/${path.replaceAll("\\", "/")}`).filter((path) => path.endsWith(".rs"))).sort();

const waited = /^(\w+)\s*\.commit\(\);\s*(?:\1\s*\.waitUntilCompleted\(\);|(?:\w+::)*wait_until_rendered\(&\1\)|(?:\w+::)*wait_for_gpu\(\s*\|\|\s*\1\s*\.status\(\),)/;
const leftBehind = (source) => {
  const code = maskLiterals(withoutComments(source));
  return [...code.matchAll(/(?:\b\w+\s*)?\.commit\(\)/g)]
    .filter(({ index }) => !waited.test(code.slice(index)))
    .map(({ index }) => [...code.slice(0, index).matchAll(/\bfn\s+(\w+)/g)].at(-1)?.[1] ?? "outside a function");
};
const usesMetal = (path, source) => metalOnly.test(path) || /\bMTL[A-Z]|\bobjc2_metal\b|\bcommandBuffer\w*\(/.test(source);

test("no process leaves a frame on the GPU when it ends (#19004)", () => {
  const drawing = sources.filter((path) => usesMetal(path, read(path)));
  for (const path of [submit, metal, layerTests]) assert.ok(drawing.includes(path), path);
  for (const path of drawing) assert.deepEqual(leftBehind(read(path)), path === submit ? ["submit"] : [], `${path}: commit through frames_at_exit::submit, or wait for the frame in the very next statement; a test process that ends first makes the CI Macs fail another test's frame`);
  assert.match(withoutComments(read(submit)), /running::watch\(frame\);\s*frame\.commit\(\);/);
});

test("the check sees tests, and only a wait that surely runs counts", () => {
  for (const path of [layerTests, metal]) {
    const lost = read(path).replace(/(\.commit\(\);)\s*(?:crate::metal_renderer::)?wait_until_rendered\(&\w+\)[^;]*;/, "$1");
    assert.notEqual(lost, read(path), path);
    assert.equal(leftBehind(lost).length, 1, `${path}: a test that lost its wait is noticed`);
  }
  const early = 'static SENT: LazyLock<()> = LazyLock::new(|| { let frame = queue.commandBuffer().unwrap(); frame.commit(); });\n';
  assert.deepEqual(leftBehind(early + read(layerTests)), ["outside a function"]);
  const inferred = "\nfn a(queue: &Queue) { let frame = queue.commandBuffer().unwrap(); frame.commit(); }\n";
  assert.ok(!usesMetal(glowTests, read(glowTests)));
  for (const added of [inferred, "\nuse objc2_metal::*;\n"]) assert.ok(usesMetal(glowTests, read(glowTests) + added), added);
  assert.deepEqual(leftBehind(read(glowTests) + inferred), ["a"]);
  for (const code of [
    "fn a() { frame.commit(); }",
    "fn a() { queue.commandBuffer()?.commit(); }",
    "fn a() { frame.commit(); let unused = || frame.waitUntilCompleted(); }",
    "fn a() { frame.commit(); if slow { frame.waitUntilCompleted(); } }",
    "fn a() { if drawn { frame.commit(); } frame.waitUntilCompleted(); }",
    "fn a() { frame.commit(); other.waitUntilCompleted(); }",
    "fn a() { frame.waitUntilCompleted(); frame.commit(); }",
    "fn a() { frame.commit(); }\nfn b() { frame.waitUntilCompleted(); }",
    "#[cfg(test)]\nmod tests {\n    #[test]\n    fn a() { frame.commit(); }\n}",
  ]) assert.equal(leftBehind(code).length, 1, code);
  for (const code of [
    "fn a() { submit(&frame); }",
    "fn a() { frame.commit();\n frame.waitUntilCompleted(); }",
    "fn a() { frame.commit(); crate::metal_renderer::wait_until_rendered(&frame)?; }",
    "fn a() { frame.commit(); wait_for_gpu(|| frame.status(), || frame.error(), now)?; }",
    "fn a() { CATransaction::commit(); }",
  ]) assert.deepEqual(leftBehind(code), [], code);
});
