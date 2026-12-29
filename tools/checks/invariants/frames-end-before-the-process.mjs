import assert from "node:assert/strict";
import { readdirSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { maskLiterals, read, root, withoutComments } from "../../../scripts/lib/gpui-source.mjs";

const submit = "third_party/gpui/gpui_apple/src/metal_renderer/frames_at_exit.rs";
const metal = "third_party/gpui/gpui_apple/src/metal_renderer.rs";
const layerTests = "third_party/gpui/gpui_apple/src/fast/layers/tests.rs";
const glowTests = "crates/app/src/power_up/tests/glow_timing.rs";
const metalOnly = /^third_party\/gpui\/gpui_(?:apple|macos)\//;
const sources = ["third_party/gpui", "crates"].flatMap((folder) => readdirSync(join(root, folder), { recursive: true })
  .map((path) => `${folder}/${path.replaceAll("\\", "/")}`).filter((path) => path.endsWith(".rs"))).sort();

const frameMessage = /(?:\blet\s+_\s*:\s*\(\s*\)\s*=\s*)?(?:::)?\b(?:\w+::)*msg_send!\s*\[\s*(?:&\s*\*?\s*)?(\w+(?:\.\w+)*)\s*,\s*(commit|waitUntilCompleted)\s*\]/g;
const waited = /^(\w+(?:\.\w+)*)\s*\.commit\(\);\s*(?:\1\s*\.waitUntilCompleted\(\);|(?:\w+::)*wait_until_rendered\(&\1\)|(?:\w+::)*wait_for_gpu\(\s*\|\|\s*\1\s*\.status\(\),)/;
function isTransaction(before, receiver) {
  const scopes = [false];
  const events = /\bfn\s+\w+[^{};]*\{|[{}]|\blet\s+(?:mut\s+)?(\w+)\s*(?::[^;={}]+)?=\s*((?:\w+::)*class!\(\s*CATransaction\s*\)\s*;)?/g;
  for (const [token, name, transaction] of before.matchAll(events)) {
    if (token === "{") scopes.push(scopes.at(-1));
    else if (token.startsWith("fn")) scopes.push(false);
    else if (token === "}") scopes.pop();
    else if (name === receiver) scopes[scopes.length - 1] = Boolean(transaction);
  }
  return scopes.at(-1);
}
function normalizeMessage(call, receiver, method, index, code) {
  if (method === "commit" && code.includes("CATransaction") && isTransaction(code.slice(0, index), receiver)) return call;
  return receiver + "." + method + "()";
}
const leftBehind = (source) => {
  const code = maskLiterals(withoutComments(source))
    .replace(/(?:::)?\b(?:\w+::)*MTLCommandBuffer\s*::\s*(commit|waitUntilCompleted)\s*\(\s*(?:&\s*\*?\s*)?(\w+(?:\.\w+)*)\s*,?\s*\)/g, "$2.$1()")
    .replace(frameMessage, normalizeMessage);
  return [...code.matchAll(/(?:(?<![\w.])\w+(?:\.\w+)*\s*)?\.commit\(\)/g)]
    .filter(({ index }) => !waited.test(code.slice(index)))
    .map(({ index }) => [...code.slice(0, index).matchAll(/\bfn\s+(\w+)/g)].at(-1)?.[1] ?? "outside a function");
};
const usesMetal = (path, source) => metalOnly.test(path) || /\bMTL[A-Z]|\bobjc2_metal\b|\bcommandBuffer\w*\(/.test(source) || (source.includes("msg_send!") && source.search(frameMessage) !== -1);

test("no process leaves a frame on the GPU when it ends (#19004)", () => {
  const drawing = sources.filter((path) => usesMetal(path, read(path)));
  for (const path of [submit, metal, layerTests]) assert.ok(drawing.includes(path), path);
  for (const path of drawing) assert.deepEqual(leftBehind(read(path)), path === submit ? ["submit"] : [], `${path}: commit through frames_at_exit::submit, or wait for the frame in the very next statement; a test process that ends first makes the CI Macs fail another test's frame`);
  assert.match(withoutComments(read(submit)), /running::watch\(frame\);\s*frame\.commit\(\);/);
});

test("nested Rust comments hide commits through the outer close without shifting later code", () => {
  const literal = 'let label = r#"/* text */"#;';
  const comment = '/* a /* b /* c */ */\n" frame.commit(); */';
  const after = "fn live() { frame.commit(); }";
  const code = literal + comment + after;
  assert.equal(withoutComments(code), literal + comment.replace(/[^\n]/g, " ") + after);
  assert.deepEqual(leftBehind(code), ["live"]);
});

test("Rust lifetimes do not quote comment openers", () => {
  const signature = "fn f<'a>(x: &'a T) -> &'a T { } ";
  const chars = String.raw`let c = '/'; let quote = '\'';`;
  for (const code of [signature, chars]) assert.equal(withoutComments(code + "// don't; frame.commit();").trimEnd(), code.trimEnd());
});

test("qualified GPU calls wait on the complete receiver", () => {
  for (const commit of ["objc2_metal::MTLCommandBuffer::commit(&self.frame)", "objc2::msg_send![self.frame, commit]", "self.frame.commit()"]) {
    const start = "fn draw() { " + commit + "; ";
    assert.deepEqual(leftBehind(start + "}"), ["draw"], commit);
    assert.deepEqual(leftBehind(start + "let _: () = msg_send![frame, waitUntilCompleted]; }"), ["draw"], commit);
    assert.deepEqual(leftBehind(start + "let _: () = objc2::msg_send![self.frame, waitUntilCompleted]; }"), [], commit);
    assert.deepEqual(leftBehind(start + "objc2_metal::MTLCommandBuffer::waitUntilCompleted(&self.frame); }"), [], commit);
  }
});

test("a local Core Animation transaction is not a GPU frame", () => {
  const binding = "fn a() { let transaction = class!(CATransaction); ";
  assert.deepEqual(leftBehind(binding + "let _: () = msg_send![transaction, commit]; }"), []);
  assert.deepEqual(leftBehind(binding + "let transaction = queue.commandBuffer(); msg_send![transaction, commit]; }"), ["a"]);
});

test("a transaction shadow only affects commits inside its block", () => {
  const frame = "let transaction = queue.commandBuffer().unwrap(); ";
  const animation = "let transaction = class!(CATransaction); ";
  const commit = "let _: () = msg_send![&*transaction, commit]; ";
  const draw = (body) => leftBehind("fn draw() { unsafe { " + body + "} }");
  assert.deepEqual(draw(frame + "{ " + animation + "let _: () = msg_send![transaction, commit]; } " + commit), ["draw"]);
  assert.deepEqual(draw(animation + "{ " + frame + "} " + commit), []);
  assert.deepEqual(draw(frame + "{ " + animation + "} { " + commit + "}"), ["draw"]);
  assert.deepEqual(draw(animation + "{ { " + commit + "} }"), []);
  assert.deepEqual(draw(animation + "fn inner(transaction: Buffer) { " + commit + "}"), ["inner"]);
});

for (const commit of ["MTLCommandBuffer::commit(&frame)", "msg_send![frame, commit]"]) {
  test("the GPU check follows " + commit + " to the same frame's wait", () => {
    const source = "fn draw() { " + commit + ";";
    assert.ok(usesMetal(glowTests, source));
    assert.deepEqual(leftBehind(source + " }"), ["draw"]);
    assert.deepEqual(leftBehind(source + " other.waitUntilCompleted(); }"), ["draw"]);
    assert.deepEqual(leftBehind(source + " frame.waitUntilCompleted(); }"), []);
    assert.deepEqual(leftBehind(source + " MTLCommandBuffer::waitUntilCompleted(&frame); }"), []);
    assert.deepEqual(leftBehind(source + " let _: () = msg_send![frame, waitUntilCompleted]; }"), []);
    assert.deepEqual(leftBehind('fn label() { let s = "' + commit + '"; }'), []);
  });
}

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
    "fn a() { let _: () = msg_send![class!(CATransaction), commit]; }",
  ]) assert.deepEqual(leftBehind(code), [], code);
});
