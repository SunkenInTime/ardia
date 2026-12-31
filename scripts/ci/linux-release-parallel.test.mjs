import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { STUCK } from "../lib/stuck.mjs";
import { workflows } from "./workflows.mjs";

const { package: packaging, sign, test: verify } = workflows["_os-linux"].jobs;
const { run } = verify.steps.find(({ name }) => name === "Verify packages, install and smoke test");
const bash = { skip: process.platform === "win32" && "drives bash scripts" };
const CHECKS = {
  deb: "scripts/build/linux/deb-install-test.sh",
  rpm: "scripts/build/linux/rpm-install-test.sh",
  flatpak: "scripts/build/linux/flatpak-install-test.sh",
  appimage: "scripts/ci/desktop.sh",
};

function verifyRelease(t, broken = {}) {
  const dir = mkdtempSync(join(tmpdir(), "linux-release-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const script = (path, body) => {
    mkdirSync(dirname(join(dir, path)), { recursive: true });
    writeFileSync(join(dir, path), `#!/bin/bash\n${body}\n`, { mode: 0o755 });
  };
  script("bin/timeout", 'echo "$1 $2 $3" >>"$RUNNER_TEMP/limits"\nshift 3\nexec "$@"');
  script("scripts/build/linux/release-assets.sh", `echo "$*" >"$RUNNER_TEMP/assets.ran"\n${broken.assets ?? ""}`);
  for (const [name, path] of Object.entries(CHECKS)) script(path, `echo "$*" >"$RUNNER_TEMP/${name}.ran"\necho "${name} says hello"\n${broken[name] ?? ""}`);
  const count = `wait() {
  [ -e "$RUNNER_TEMP/launched" ] || echo "\${#pids[@]}" >"$RUNNER_TEMP/launched"
  builtin wait "$@"
}
`;
  const result = spawnSync("bash", ["--noprofile", "--norc", "-ec", count + run], {
    cwd: dir,
    encoding: "utf8",
    timeout: STUCK,
    env: { ...process.env, PATH: `${join(dir, "bin")}:${process.env.PATH}`, RUNNER_TEMP: dir, CPU: "arm64", VERSION: "1.0.0" },
  });
  const read = (name) => (existsSync(join(dir, name)) ? readFileSync(join(dir, name), "utf8").trim() : null);
  return { ...result, read };
}

test("a release's four package checks all start before it waits for any of them", bash, (t) => {
  const { status, stdout, stderr, read } = verifyRelease(t);
  assert.equal(status, 0, stdout + stderr);
  assert.equal(read("launched"), "4");
  assert.match(read("assets.ran"), /\/linux 1\.0\.0 --cpu arm64$/);
  assert.match(read("deb.ran"), /^\S+\/linux\/Ardia-1\.0\.0-linux-arm64\.deb$/);
  assert.match(read("rpm.ran"), /^--cpu arm64 \S+\/linux\/Ardia-1\.0\.0-linux-arm64\.rpm$/);
  assert.match(read("flatpak.ran"), /^--cpu arm64 \S+\/linux\/Ardia-1\.0\.0-linux-arm64\.flatpak$/);
  assert.match(read("appimage.ran"), /^linux-smoke --package \S+\/linux\/Ardia-1\.0\.0-linux-arm64\.AppImage --out \S+\/smoke --expected-version 1\.0\.0 --require-ubo$/);
  assert.deepEqual(read("limits").split("\n"), Array(4).fill("-k 1m 30m"));
  for (const name of Object.keys(CHECKS)) assert.match(stdout, new RegExp(`::group::${name} \\(exit 0\\)\n${name} says hello\n${name} ended after \\d+s with exit 0\n::endgroup::`));
  assert.doesNotMatch(stdout, /::error::/);
});

test("package checks don't start when the release assets are wrong", bash, (t) => {
  const { status, read } = verifyRelease(t, { assets: "exit 3" });
  assert.equal(status, 3);
  for (const name of Object.keys(CHECKS)) assert.equal(read(`${name}.ran`), null, name);
});

for (const name of Object.keys(CHECKS))
  test(`a failed ${name} check fails the release and shows its log, and the others still finish`, bash, (t) => {
    const { status, stdout, read } = verifyRelease(t, { [name]: "echo last words >&2\nexit 7" });
    assert.equal(status, 7);
    assert.match(stdout, new RegExp(`::group::${name} \\(exit 7\\)\n${name} says hello\nlast words\n${name} ended after \\d+s with exit 7\n::endgroup::\n::error::The ${name} check failed with exit 7`));
    assert.equal(stdout.match(/::error::/g).length, 1);
    for (const other of Object.keys(CHECKS)) assert.notEqual(read(`${other}.ran`), null, other);
  });

test("every failed package check is reported, and the step exits with the first one's code", bash, (t) => {
  const { status, stdout } = verifyRelease(t, { deb: "exit 4", appimage: "kill -9 $$" });
  assert.equal(status, 4);
  assert.match(stdout, /::error::The deb check failed with exit 4/);
  assert.match(stdout, /::error::The appimage check failed with exit 137/);
});

test("exit codes come only from the parent shell's wait, with no polling", () => {
  assert.deepEqual(run.match(/\bwait\b.*/g), ['wait "${pids[$i]}" || rc=$?']);
  assert.doesNotMatch(run, /\bsleep\b|\bkill -0\b|\buntil\b|\bwhile\b/);
});

test("the Linux jobs that run on Blacksmith hold no secrets, and signing stays on GitHub", () => {
  for (const job of [packaging, verify]) {
    assert.match(job["runs-on"], /blacksmith-/);
    assert.doesNotMatch(job["runs-on"], /'ubuntu-/);
    assert.doesNotMatch(JSON.stringify(job), /secrets\./);
  }
  assert.equal(sign["runs-on"], "ubuntu-24.04");
});

test("the release check installs what the RPM test needs to sign on the host", () => {
  const { run: install } = verify.steps.find(({ name }) => name === "Install Linux smoke runtime packages");
  for (const name of ["rpm", "cpio", "createrepo-c", "gnupg"]) assert.ok(install.split(/\s+/).includes(name), name);
});

test("the Flatpak encoder can use every processor of the largest packaging runner", () => {
  const source = readFileSync(new URL("../build/linux/flatpak-xz.c", import.meta.url), "utf8");
  const [, cap] = source.match(/cpus > (\d+) \? \1 : cpus/);
  const processors = [...packaging["runs-on"].matchAll(/blacksmith-(\d+)vcpu/g)].map(([, count]) => Number(count));
  assert.equal(processors.length, 2);
  assert.ok(Number(cap) >= Math.max(...processors), `${cap} threads for ${processors} processors`);
});
