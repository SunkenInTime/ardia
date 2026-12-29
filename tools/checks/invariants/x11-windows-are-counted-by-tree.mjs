import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { lstatSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { read, root } from "../../../scripts/lib/gpui-source.mjs";

const SEARCH = /\bxdotool\b[^\n]*\bsearch\b[^\n]*--pid\b/;
const known = {
  "scripts/dev/agent/real_input.py": "takes the largest window, which is never a page inside another one",
  "scripts/perf/desktop/vitals/instance.mjs": "leaves out windows that lie in another match",
};

test("a script never counts what xdotool finds for a process as browser windows (#18511)", () => {
  for (const line of ['spawnSync("xdotool", ["search", "--onlyvisible", "--pid", pid])', "xdotool search --pid $pid | wc -l"]) assert.match(line, SEARCH);
  const files = execFileSync("git", ["ls-files", "-z", "--", "scripts", ".github"], { cwd: root, encoding: "utf8" }).split("\0").filter(Boolean);
  const found = files.filter((path) => !/\.test\.mjs$|\/test_[^/]+$|\.md$|^tools\/checks\/invariants\//.test(path) && lstatSync(join(root, path)).isFile() && SEARCH.test(read(path)));
  assert.deepEqual(found.sort(), Object.keys(known).sort(), "on X11 a page is a window inside its browser window: ask x11-windows.py which matches lie in another");
  const counter = read("scripts/perf/desktop/vitals/instance.mjs");
  assert.match(counter, /browserWindows\(matched, JSON\.parse\(r\.stdout\)\) : null;/);
  assert.match(counter, /return windows && windows\.length;/);
  assert.doesNotMatch(counter, /xWindows\([^)]*\)\s*(?:\?\.)?\.?length\s*;/);
});
