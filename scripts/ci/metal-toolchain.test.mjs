import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { requirePackage } from "../lib/packages.cjs";
import { STUCK } from "../lib/stuck.mjs";

const YAML = requirePackage("yaml");

const here = dirname(fileURLToPath(import.meta.url));
const repo = join(here, "..", "..");
const script = join(here, "metal-toolchain.sh");

test("nothing but scripts/ci/metal-toolchain.sh downloads the Metal toolchain", () => {
  const found = execFileSync("git", ["-C", repo, "grep", "-l", "-e", ["-downloadComponent", "MetalToolchain"].join(" "), "--", ".github", "scripts"], { encoding: "utf8" })
    .split("\n")
    .filter(Boolean);
  assert.deepEqual(found, ["scripts/ci/metal-toolchain.sh"], "call scripts/ci/metal-toolchain.sh instead: it retries Apple's catalog and waits for the mount");
});

test("the Agent check workflow runs main's own CI scripts, never the checked-out branch's", () => {
  const workflow = readFileSync(join(repo, ".github/workflows/agent-check.yml"), "utf8");
  const steps = workflow.split("\n  cleanup:")[0].split("\n").filter((line) => !/^\s+description:/.test(line));
  const fromBranch = steps.filter((line) => /scripts\//.test(line) && !/\.agent-check-tools\/scripts\/|^\s+\/scripts\/(ci\/|build\/linux\/apt-install\.sh)$/.test(line));
  assert.deepEqual(fromBranch, [], "it runs on main's workflow against any branch, so its own steps take scripts from .agent-check-tools (github.workflow_sha)");
  assert.match(workflow, /ref: \$\{\{ github\.workflow_sha \}\}\n\s+path: \.agent-check-tools/);
});

function stubs(t, { failedFetches = 0, mountAfterPolls = 0, installed = false }) {
  const dir = mkdtempSync(join(tmpdir(), "metal-toolchain-test-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const bin = join(dir, "bin");
  mkdirSync(bin);
  const state = join(dir, "state");
  mkdirSync(state);
  if (installed) writeFileSync(join(state, "mounted"), "");
  const write = (name, body) => {
    writeFileSync(join(bin, name), `#!/bin/bash\nstate=${JSON.stringify(state)}\n${body}\n`);
    chmodSync(join(bin, name), 0o755);
  };
  write("xcrun", '[ "$1" = metal ] && [ -e "$state/mounted" ]');
  write(
    "xcodebuild",
    `echo "$*" >> "$state/calls"
case "$1" in
  -downloadComponent)
    n=$(( $(cat "$state/fetches" 2>/dev/null || echo 0) + 1 )); echo $n > "$state/fetches"
    [ $n -gt ${failedFetches} ] || { echo "xcodebuild: error: Failed fetching catalog" >&2; exit 70; }
    touch "$state/downloaded" ;;
  -showComponent)
    n=$(( $(cat "$state/polls" 2>/dev/null || echo 0) + 1 )); echo $n > "$state/polls"
    [ -e "$state/downloaded" ] && [ $n -ge ${mountAfterPolls} ] && touch "$state/mounted"; true ;;
  -version) echo "Build version 27A1" ;;
esac`,
  );
  write("sleep", 'echo "$1" >> "$state/sleeps"');
  const run = () => spawnSync(script, [], { encoding: "utf8", env: { ...process.env, PATH: `${bin}:${process.env.PATH}` } });
  const read = (name) => {
    try {
      return readFileSync(join(state, name), "utf8").trim().split("\n").filter(Boolean);
    } catch {
      return [];
    }
  };
  return { run, read, dir, bin };
}

test("an installed toolchain is left alone", (t) => {
  const { run, read } = stubs(t, { installed: true });
  assert.equal(run().status, 0);
  assert.deepEqual(read("calls"), []);
});

test("failed catalog fetches are retried 20 and 40 s apart, then it waits for the mount", (t) => {
  const { run, read } = stubs(t, { failedFetches: 2, mountAfterPolls: 3 });
  const result = run();
  assert.equal(result.status, 0, result.stderr);
  assert.equal(read("fetches")[0], "3");
  assert.deepEqual(read("sleeps"), ["20", "40", "5", "5"]);
});

test("four failed fetches fail with Apple's catalog named", (t) => {
  const { run, read } = stubs(t, { failedFetches: 4 });
  const result = run();
  assert.equal(result.status, 1);
  assert.match(result.stderr, /catalog didn't serve the Metal toolchain after 4 tries/);
  assert.deepEqual(read("sleeps"), ["20", "40", "60"]);
});

test("a download that never mounts fails after 30 s with the Xcode build", (t) => {
  const { run, read } = stubs(t, { mountAfterPolls: 1000 });
  const result = run();
  assert.equal(result.status, 1);
  assert.match(result.stderr, /didn't mount for Xcode 27A1/);
  assert.equal(read("sleeps").length, 6);
});

test("xcode-cache-build reads version.plist without invoking xcodebuild and falls back when absent", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "xcode-cache-build-test-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const bin = join(dir, "bin");
  const contents = join(dir, "Xcode.app/Contents");
  const devDir = join(contents, "Developer");
  mkdirSync(bin, { recursive: true });
  mkdirSync(devDir, { recursive: true });
  writeFileSync(
    join(contents, "version.plist"),
    `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>ProductBuildVersion</key><string>27C47</string></dict></plist>
`,
  );
  writeFileSync(
    join(bin, "plutil"),
    `#!/bin/bash\n[ "$1" = -extract ] && [ "$3" = raw ] || exit 1\nexec env -u DEVELOPER_DIR python3 -I -c 'import plistlib, sys; print(plistlib.load(open(sys.argv[2], "rb"))[sys.argv[1]])' "$2" "$4"\n`,
    { mode: 0o755 },
  );
  const calls = join(dir, "xcodebuild.calls");
  writeFileSync(
    join(bin, "xcodebuild"),
    `#!/bin/bash\necho "$*" >> ${JSON.stringify(calls)}\necho "Xcode 27.0"\necho "Build version 27F99"\n`,
    { mode: 0o755 },
  );
  const out = join(dir, "github.out");
  const env = { ...process.env, PATH: `${bin}:${process.env.PATH}`, DEVELOPER_DIR: devDir, GITHUB_OUTPUT: out };
  const fromPlist = spawnSync(join(here, "xcode-cache-build.sh"), [], { encoding: "utf8", env });
  assert.equal(fromPlist.status, 0, fromPlist.stderr);
  assert.equal(readFileSync(out, "utf8").trim(), "build=27C47");
  assert.throws(() => readFileSync(calls, "utf8"));

  rmSync(join(contents, "version.plist"));
  writeFileSync(out, "");
  const fallback = spawnSync(join(here, "xcode-cache-build.sh"), [], { encoding: "utf8", env });
  assert.equal(fallback.status, 0, fallback.stderr);
  assert.equal(readFileSync(out, "utf8").trim(), "build=27F99");
  assert.equal(readFileSync(calls, "utf8").trim(), "-version");
});

test("metal-fallback xcrun waits for background Metal installation and surfaces failures", (t) => {
  const { dir, bin, read } = stubs(t, {});
  const statusFile = join(dir, "metal.rc");
  const logFile = join(dir, "metal.log");
  writeFileSync(logFile, "background metal setup\n");
  const fallback = join(repo, "scripts/ci/metal-fallback/xcrun");
  const env = {
    ...process.env,
    PATH: `${bin}:${process.env.PATH}`,
    RUNNER_TEMP: dir,
    GITHUB_WORKSPACE: repo,
    ARDIA_METAL_STATUS_FILE: statusFile,
    ARDIA_METAL_LOG_FILE: logFile,
  };
  const invoke = (...args) =>
    spawnSync("bash", ["-ec", 'exec() { echo "$@"; }; source "$0"', fallback, ...args], { env, encoding: "utf8" });

  writeFileSync(statusFile, "1\n");
  const failed = invoke("-sdk", "macosx", "metal", "-v");
  assert.equal(failed.status, 1);
  assert.match(failed.stderr, /background metal setup/);
  assert.match(failed.stderr, /::error::metal failed/);
  assert.deepEqual(read("calls"), []);

  rmSync(statusFile);
  const delayed = spawnSync(
    "bash",
    [
      "-ec",
      '(sleep 0.3; printf "0\\n" > "$ARDIA_METAL_STATUS_FILE.part" && mv "$ARDIA_METAL_STATUS_FILE.part" "$ARDIA_METAL_STATUS_FILE") & exec() { echo "$@"; }; source "$0" -sdk macosx metal -v',
      fallback,
    ],
    { env, encoding: "utf8" },
  );
  assert.equal(delayed.status, 0, delayed.stderr);
  assert.equal(delayed.stdout.trim(), "/usr/bin/xcrun -sdk macosx metal -v");
  assert.match(delayed.stderr, /background metal setup/);
  assert.deepEqual(read("calls"), []);
});


test("the Mac's build always prepares Metal before compiling", () => {
  const { jobs } = YAML.parse(readFileSync(join(repo, ".github/workflows/_os-macos.yml"), "utf8"));
  assert.equal(jobs.build.steps.find(({ id }) => id === "rust").with.metal, "true");
});
