import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { closedPath, refusedHere } from "./closed-path.mjs";

test("a Mac is refused unless it is a CI runner or the named throwaway Mac", () => {
  const refused = (env, platform = "darwin") => refusedHere("made-up", { env, platform, host: "mac-1" });
  assert.match(refused({}), /made-up: only in GitHub Actions .*mac-1/);
  assert.match(refused({ ARDIA_THROWAWAY_HOST: "mac-2" }), /only in GitHub Actions/);
  assert.match(refused({ ARDIA_THROWAWAY_HOST: "" }), /only in GitHub Actions/);
  assert.equal(refused({ ARDIA_THROWAWAY_HOST: "mac-1" }), false);
  assert.equal(refused({ GITHUB_ACTIONS: "true" }), false);
  assert.equal(refused({}, "linux"), false);
});

test("a closed path answers only for the tools it was given, and keeps a stand-in that is already there", { skip: process.platform === "win32" && "it writes shell scripts" }, (t) => {
  const bin = mkdtempSync(join(tmpdir(), "closed-path-"));
  t.after(() => rmSync(bin, { recursive: true, force: true }));
  writeFileSync(join(bin, "cat"), "#!/bin/sh\necho stand-in\n", { mode: 0o755 });
  const run = (script) => spawnSync("/bin/bash", ["--norc", "-c", script], { encoding: "utf8", env: { PATH: closedPath(bin, ["cat", "sed"]) } });
  assert.equal(run("echo a | sed s/a/b/").stdout, "b\n");
  assert.equal(run("cat /dev/null").stdout, "stand-in\n");
  assert.equal(run("ls /").status, 127);
  assert.throws(() => closedPath(bin, ["no-such-tool-here"]), /no no-such-tool-here/);
});
