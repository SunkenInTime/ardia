import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../../", import.meta.url));
const skill = ".agents/skills/release/scripts";
const PREFIXES = {
  [`${skill}/carryover.sh`]: "ac-carryover",
  [`${skill}/channel-test.sh`]: "ac-channel-test",
  [`${skill}/delta-test.sh`]: "ac-delta-test",
  [`${skill}/gpui-smoke.sh`]: "ac-gpui-smoke",
  [`${skill}/update-test.sh`]: "ac-update-test",
  "scripts/release/cli-bootstrap-smoke.sh": "ac-cli",
  "scripts/release/token-smoke.sh": "ac-token",
};
const NOTHING = ["chmod", "defaults", "pkill", "seq", "sleep", "mkdir"];
const unixTest = (name, run) => test(name, { skip: process.platform === "win32" && "the release checks run on macOS" }, run);

function folderLines(script) {
  const lines = readFileSync(join(root, script), "utf8").split("\n");
  const from = lines.findIndex((line) => line.includes("mktemp -d"));
  const to = lines.findIndex((line, at) => at > from && /^trap .* EXIT$/.test(line));
  assert.ok(from >= 0 && to > from, `${script} makes a work folder and then sets its trap`);
  return lines.slice(from, to + 1).join("\n");
}

function runFolderLines(t, script, { mktemp, after = ":" }) {
  const top = realpathSync(mkdtempSync(join(tmpdir(), "work-folders-")));
  t.after(() => rmSync(top, { recursive: true, force: true }));
  const [bin, checkout, temp] = ["bin", "checkout", "temp"].map((name) => join(top, name));
  for (const dir of [bin, checkout, temp]) mkdirSync(dir);
  const deleted = join(top, "deleted.log");
  writeFileSync(deleted, "");
  const program = (name, text) => {
    writeFileSync(join(bin, name), `#!/bin/sh\n${text}\n`);
    chmodSync(join(bin, name), 0o755);
  };
  program("rm", `printf '%s\\n' "$*" >> '${deleted}'`);
  program("mktemp", mktemp);
  for (const name of NOTHING) program(name, "exit 0");
  const made = join(temp, `${PREFIXES[script]}.abc123`);
  const text = `set -euo pipefail\nardia_ls_forget() { :; }\ntest_id=made-up new_test_id=made-up app=made-up earlier=""\n${folderLines(script)}\necho "went on in $work"\n${after}\n`;
  const result = spawnSync("/bin/bash", ["--norc", "-c", text], {
    cwd: checkout,
    encoding: "utf8",
    env: { PATH: bin, HOME: top, TMPDIR: temp, AC_SCRATCH_TMP: temp, MADE: made },
  });
  return { ...result, deletions: readFileSync(deleted, "utf8").split("\n").filter((line) => line.startsWith("-rf")), checkout, made };
}

for (const script of Object.keys(PREFIXES)) {
  const name = basename(script);
  unixTest(`${name} stops and deletes nothing when its work folder can't be made`, (t) => {
    const run = runFolderLines(t, script, { mktemp: "echo 'mktemp: no space left' >&2; exit 1" });
    assert.deepEqual(run.deletions, [], run.stdout);
    assert.notEqual(run.status, 0);
    assert.doesNotMatch(run.stdout, /went on/);
  });

  unixTest(`${name} stops and deletes nothing when mktemp answers with no name or a folder that isn't there`, (t) => {
    for (const mktemp of ["exit 0", 'echo "$MADE"']) {
      const run = runFolderLines(t, script, { mktemp });
      assert.deepEqual(run.deletions, [], run.stdout);
      assert.notEqual(run.status, 0);
    }
  });

  unixTest(`${name} deletes the folder it made, and nothing else`, (t) => {
    const run = runFolderLines(t, script, { mktemp: `/bin/mkdir "$MADE" && echo "$MADE"` });
    assert.equal(run.status, 0, run.stderr);
    assert.ok(existsSync(run.made));
    assert.deepEqual(run.deletions, [`-rf ${run.made}`]);
  });

  unixTest(`${name} never deletes a folder without its own prefix`, (t) => {
    const run = runFolderLines(t, script, { mktemp: `/bin/mkdir "$MADE" && echo "$MADE"`, after: "work=$PWD" });
    assert.deepEqual(run.deletions, []);
    assert.match(run.stderr, /not deleting .*checkout/);
  });
}
