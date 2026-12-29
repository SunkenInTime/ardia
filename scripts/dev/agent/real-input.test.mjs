import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const REPO = fileURLToPath(new URL("../../../", import.meta.url));

test("real_input.py maps keys and points and sends nothing to the wrong app", () => {
  const run = spawnSync("python3", ["-B", "scripts/dev/agent/test_real_input.py"], { cwd: REPO, encoding: "utf8", timeout: 60_000 });
  assert.equal(run.status, 0, `${run.error ?? ""}${run.stderr}`);
  assert.match(run.stderr, /Ran \d+ tests/);
});
