import assert from "node:assert/strict";
import { test } from "node:test";
import { app, files, functionBody, production, read } from "../../../scripts/lib/gpui-source.mjs";

const harmless = {
  [`${app}/spawn/pty.rs`]: "reads its launcher's own status pipe, which closes when the program starts",
  [`${app}/system_probe/browser.rs`]: "only its tests start a program",
};
const takesOutput = /\bstd(?:out|err)\s*\.\s*take\(\)|\bwait_with_output\b|\.output\(\)/;
const readsToTheEnd = /\bread_to_(?:end|string)\b|\bwait_with_output\b|\.output\(\)|\bio::copy\(/;

test("the app never waits for the end of a program's output, which a child it started can hold open (#18171)", () => {
  const sources = files(app, (path) => path.endsWith(".rs") && !/\/tests\/|\/tests\.rs$|_tests\.rs$|\/test_[a-z_]+\.rs$/.test(path));
  const found = sources.filter((path) => {
    const code = production(read(path));
    return takesOutput.test(code) && readsToTheEnd.test(code);
  });
  assert.deepEqual(found.sort(), Object.keys(harmless).sort(), "take what has arrived when the program exits, as spawn/answer.rs does");
  const shared = production(read(`${app}/spawn/answer.rs`));
  const run = functionBody(shared, "follow") ?? "";
  assert.match(shared, /pipe\.filter\(never_waits\)/, "reading its output never blocks");
  assert.match(run, /let ended = helper\.ended\(\);\s*helper\.take_ready\(\);\s*match ended/, "the last read comes after the exit, so the answer is whole");
});
