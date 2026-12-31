import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { read, root } from "../../../scripts/lib/gpui-source.mjs";

const UBO_SCRIPT = "crates/app/resources/ubo.sh";
const KNOWN_COPIES = ["packaging/cli/install.sh = plugins/cli/install.sh"];
const LONG = 150;
const linesOf = (text) => new Set(text.split("\n").map((line) => line.trim()).filter((line) => line.length > 12));

function copies(scripts) {
  const long = scripts.map(([path, text]) => [path, linesOf(text)]).filter(([, lines]) => lines.size >= LONG);
  return long.flatMap(([path, lines], index) => long.slice(index + 1).filter(([, other]) => {
    const [small, large] = lines.size < other.size ? [lines, other] : [other, lines];
    return [...small].filter((line) => large.has(line)).length >= small.size * 0.8;
  }).map(([other]) => [path, other].sort().join(" = ")));
}

const tracked = () => execFileSync("git", ["-C", root, "ls-files", "-z", "--", "*.sh", ":!third_party"], { encoding: "utf8" })
  .split("\0").filter((path) => path && existsSync(join(root, path))).map((path) => [path, read(path)]);

test("no long shell script is kept twice, and ubo.sh alone pins and patches uBlock Origin", () => {
  const scripts = tracked();
  assert.deepEqual(scripts.filter(([, text]) => /^UBO_SHA256=/m.test(text)).map(([path]) => path), [UBO_SCRIPT]);
  assert.deepEqual(copies(scripts).sort(), KNOWN_COPIES, "run the one script with a variable for what differs, and remove merged pairs from KNOWN_COPIES");
});

test("the shell copy check finds a second ubo.sh even after small edits, and leaves different scripts alone", () => {
  const ubo = read(UBO_SCRIPT);
  const copy = ubo.replace(/^vendor=.*$/m, 'vendor="$here/vendor"').replace(/^UBO_/gm, "BLOCKER_");
  assert.deepEqual(copies([[UBO_SCRIPT, ubo], ["engine/scripts/blocker.sh", copy]]), [`${UBO_SCRIPT} = engine/scripts/blocker.sh`]);
  assert.deepEqual(copies([[UBO_SCRIPT, ubo], ["scripts/build/macos.sh", read("scripts/build/macos.sh")]]), []);
});
