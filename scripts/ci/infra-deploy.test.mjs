import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmodSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const lib = fileURLToPath(new URL("../../infra/lib.sh", import.meta.url));
const TOOL = "hexclave-cli/node_modules/.bin/hexclave";
const unixTest = (name, run) => test(name, { skip: process.platform === "win32" && "deploys run on macOS and Linux" }, run);

function program(path, text) {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, `#!/bin/sh\n${text}\n`);
  chmodSync(path, 0o755);
}

function infra(t, { installed = false, npm = "" } = {}) {
  const dir = mkdtempSync(join(tmpdir(), "infra-lib-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const log = join(dir, "calls.log");
  writeFileSync(log, "");
  copyFileSync(lib, join(dir, "lib.sh"));
  const tool = join(dir, TOOL);
  const works = `echo "hexclave $*" >> "${log}"`;
  if (installed) program(tool, works);
  program(join(dir, "bin/made-tool"), works);
  program(join(dir, "bin/npm"), `echo "npm $*" >> "${log}"; ${npm || `mkdir -p "${dirname(tool)}" && cp "${join(dir, "bin/made-tool")}" "${tool}"`}`);
  program(join(dir, "bin/npx"), `echo "npx $*" >> "${log}"`);
  const env = { ...process.env, PATH: `${join(dir, "bin")}:${process.env.PATH}` };
  delete env.HEXCLAVE;
  const run = (extra = {}) => {
    const result = spawnSync("bash", ["-c", `set -euo pipefail; . "${join(dir, "lib.sh")}"; hexclave_deploy --service site`], { encoding: "utf8", env: { ...env, ...extra } });
    return { ...result, calls: readFileSync(log, "utf8").trim().split("\n").filter(Boolean) };
  };
  return { dir, run, tool };
}

const deployed = /^hexclave deploy --cloud-project-id \S+ --service site$/;

unixTest("a deploy without the tool installs it from the lockfile and never through npx", (t) => {
  const { dir, run } = infra(t);
  const { status, calls, stderr } = run();
  assert.equal(status, 0, stderr);
  assert.equal(calls.length, 2, calls.join("\n"));
  assert.equal(calls[0], `npm ci --prefix ${dir}/hexclave-cli --ignore-scripts --no-audit --no-fund`);
  assert.match(calls[1], deployed);
});

unixTest("a failed install stops the deploy", (t) => {
  const { run, tool } = infra(t, { npm: "exit 7" });
  const { status, calls } = run();
  assert.notEqual(status, 0);
  assert.equal(calls.length, 1, calls.join("\n"));
  assert.equal(existsSync(tool), false);
});

unixTest("an installed tool or a named one is used as it is", (t) => {
  const { run } = infra(t, { installed: true });
  const first = run();
  assert.equal(first.status, 0, first.stderr);
  assert.equal(first.calls.length, 1);
  assert.match(first.calls[0], deployed);
  const named = run({ HEXCLAVE: "made-tool --quiet" });
  assert.match(named.calls.at(-1), /^hexclave --quiet deploy /);
});
