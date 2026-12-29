import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { maskLiterals, read, root, withoutComments } from "../../../scripts/lib/gpui-source.mjs";
import { topLevelArgs } from "../../../scripts/lib/rust-structure.mjs";

const neverDone = /^(?:&\s*(?:mut\s+)?)?(?:move\s+)?\|\|\s*(?:false|(?:->\s*bool\s*)?\{\s*false\s*\})$/;
const shortLimit = /^(?:(?:::)?(?:std|core)::time::)?Duration::from_millis\(\s*\d{1,3}\s*\)$/;
const argsAt = (code, open) => {
  let depth = 0;
  for (let at = open; at < code.length; at++) {
    if (code[at] === "(") depth++;
    else if (code[at] === ")" && --depth === 0) return topLevelArgs(code.slice(open, at + 1).replace(/\|[^|]*\|/g, "||"));
  }
  return [];
};
const offenders = (source) => {
  const code = maskLiterals(withoutComments(source));
  return [...code.matchAll(/\bwait_\w+\(/g)]
    .filter((call) => {
      const args = argsAt(code, call.index + call[0].length - 1);
      return args.some((arg) => neverDone.test(arg)) && !args.some((arg) => shortLimit.test(arg));
    })
    .map((call) => code.slice(0, call.index).split("\n").length);
};

test("no Rust test waits for a condition that is never true, which always burns the whole time limit (#19014)", () => {
  const files = execFileSync("git", ["-C", root, "ls-files", "-z", "--", "crates/*.rs"], { encoding: "utf8" }).split("\0").filter((path) => path && existsSync(join(root, path)));
  assert.ok(files.includes("crates/app/src/control_events.rs"));
  const found = files.filter((path) => /\bwait_\w+\(/.test(read(path)))
    .flatMap((path) => offenders(read(path)).map((line) => `${path}:${line}`));
  assert.deepEqual(found, [], "wait for the state the test needs; to show that nothing was sent, send one more event through the same queue and check what came before it");
});

test("the never-true wait rule rejects long waits in any shape and allows real conditions and short limits", () => {
  for (const bad of [
    "let _ = wait_for(&buffer, &app, |_| false);",
    "let lines = wait_for(&buffer, &app, |_lines| { false });",
    "let _ = wait_for(\n    &buffer,\n    &app,\n    |_: &[Value]| false,\n);",
    "let _ = f.wait_for(Duration::from_secs(5), |_| false);",
    "let _ = f.wait_for(Duration::from_millis(5000), |_| false);",
    "wait_until_settled(&buffer, &app, || false);",
    "let _ = wait_pumping(r, || false, Duration::from_secs(3));",
    "wait_for(&buffer, &app, move |lines, app| false);",
    "wait_for(&buffer, &app, |_| -> bool { false });",
    "f.wait_for(core::time::Duration::from_millis(5000), |_| false);",
    "(wait_for(&buffer, &app, |_| false), f.wait_for(Duration::from_millis(300), |_| false));",
    'wait_for(&named(")"), &app, |_| false);',
  ]) assert.deepEqual(offenders(`\n${bad}`), [2], bad);
  for (const good of [
    "wait_until_settled(&buffer, &app, || !app.links_wait_on_hooks());",
    "let _ = wait_for(&buffer, &app, |_| waiting() == 0);",
    "let _ = f.wait_for(Duration::from_millis(300), |_| false);",
    "let _ = wait_pumping(r, || false, Duration::from_millis(300));",
    "f.wait_for(core::time::Duration::from_millis(300), |_| false);",
    "f.wait_for(::std::time::Duration::from_millis(300), |_| false);",
    "wait_for(&buffer, &app, |_| -> bool { false == app.has_pending_work() });",
    "fn wait_for(app: &AppCoordinator, found: impl Fn(&[Value]) -> bool) -> Vec<Value> {",
    "wait_for(&buffer, &app, found);\nlet none = list(|_| false);",
    "wait_for(&buffer, &app, ready).iter().any(|_| false);",
    "wait_for(&buffer, &app, |_| false == app.has_pending_work());",
    "wait_for(&buffer, &app, |_| { false == app.has_pending_work() });",
    'let example = "wait_for(&buffer, &app, |_| false)";',
    'let example = "say \\"hi\\" wait_for(&buffer, &app, |_| false)";',
    'let example = b"wait_for(&buffer, &app, |_| false)";',
    'let example = r#"a "quoted" wait_for(&buffer, &app, |_| false)"#;',
    'let example = br#"wait_for(&buffer,\n&app, |_| false)"#;',
  ]) assert.deepEqual(offenders(good), [], good);
});
