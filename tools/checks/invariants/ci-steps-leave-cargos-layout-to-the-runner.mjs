import assert from "node:assert/strict";
import { globSync } from "node:fs";
import { test } from "node:test";
import { read, root } from "../../../scripts/lib/gpui-source.mjs";

const layout = /\/(?:deps|\.fingerprint)(?![\w.-])/;
const offenders = (source) => source.split("\n").flatMap((line, index) => (layout.test(line) ? [index + 1] : []));

test("CI steps never name Cargo's old deps or .fingerprint folders, which Cargo 1.100 no longer makes", () => {
  const files = globSync([".github/workflows/*.yml", ".github/actions/**/*.{yml,sh}", "scripts/ci/*.sh"], { cwd: root });
  assert.ok(files.some((file) => file.endsWith("_os-macos.yml")) && files.some((file) => file.endsWith("rust-cache-save/action.yml")), "the workflows moved: point this check at them");
  const found = files.flatMap((file) => offenders(read(file)).map((line) => `${file}:${line}`));
  assert.deepEqual(found, [], "compiler output is in target/<profile>/build/<package>/<hash>/out: trim it with a scripts/ci/test-runner.py command, which knows both layouts");
});

test("the Cargo layout rule rejects paths into the old folders and allows skipping them by name", () => {
  for (const bad of [
    "find target/debug/deps -maxdepth 1 -type f ! -name '*.*' -delete",
    "rm -rf target/release target/debug/deps/*.exe",
    'ls "$CARGO_TARGET_DIR/debug/deps"',
    "rm -rf target/debug/.fingerprint/app-*",
  ]) assert.deepEqual(offenders(`\n${bad}`), [2], bad);
  for (const good of [
    "find target -maxdepth 4 -type d \\( -name deps -o -name .fingerprint -o -name build \\) -prune",
    "python3 -I scripts/ci/test-runner.py prune-test-programs --keep gpui_platform",
    "scripts/ci/deps.sh",
    "tools/deps-check/run",
  ]) assert.deepEqual(offenders(good), [], good);
});
