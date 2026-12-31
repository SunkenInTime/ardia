import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import "../lib/scratch-git.mjs";
import { testFolder } from "../lib/test-folder.mjs";

const root = fileURLToPath(new URL("../..", import.meta.url));
const inputs = [
  "version.env", "crates/app/src/main.rs", "crates/ui/src/lib.rs", "crates/app/resources/release/Ardia.entitlements", "third_party/gpui/gpui/src/lib.rs",
  "Cargo.toml", "Cargo.lock", "rust-toolchain.toml", "engine/patches/build/env.sh", "spec/data/official-plugins.json", "packaging/macos/dmg/DS_Store",
  "scripts/build/ubo/seed.mjs", "scripts/lib/release-note.mjs", "scripts/release/verify.sh", "LICENSE", "LICENSE.Apache-2.0", "NOTICE",
  "apps/site/src/content/release-notes/0.2.52.md",
];

function checkout() {
  const dir = testFolder("release-inputs-");
  const write = (path, body, mode = 0o644) => {
    mkdirSync(dirname(join(dir, path)), { recursive: true });
    writeFileSync(join(dir, path), body, { mode });
  };
  const git = (...args) => {
    const result = spawnSync("git", ["-c", "user.name=release", "-c", "user.email=release@example.invalid", ...args], { cwd: dir, encoding: "utf8" });
    assert.equal(result.status, 0, result.stderr);
  };
  for (const path of [...inputs, "README.md", "crates/app/Cargo.toml"]) write(path, "committed\n");
  for (const path of ["scripts/release/release.sh", "scripts/release/archive.sh", "scripts/release/lib.sh", "scripts/lib/releases.sh", "scripts/lib/paths.sh", "scripts/lib/launchservices.sh"]) {
    mkdirSync(dirname(join(dir, path)), { recursive: true });
    copyFileSync(join(root, path), join(dir, path));
  }
  write("scripts/release/engine-checks.sh", "chromium_version_of() { echo 150.0.0.0; }\nport_chromium_matches() { :; }\n");
  write("scripts/build/macos.sh", "#!/bin/sh\necho --release --brand --framework --out --skip-build --print-framework --arch\n", 0o755);
  write("engine/engine-key.sh", "#!/bin/sh\necho abc\n", 0o755);
  write("bin/node", '#!/bin/sh\nwhile [ $# -gt 0 ]; do if [ "$1" = --values-out ]; then echo release_build=150 > "$2"; fi; shift; done\n', 0o755);
  git("init", "-q");
  git("add", "-A");
  git("commit", "-qm", "release");
  const release = (...args) => spawnSync("bash", [join(dir, "scripts/release/release.sh"), "0.2.52", "--phase", "build", ...args], {
    encoding: "utf8", timeout: 30_000,
    env: {
      ...process.env, PATH: `${join(dir, "bin")}:${process.env.PATH}`, HOME: dir, GPUI_TREE: dir, ARDIA_ARCH: "arm64",
      RELEASE_ENGINE_FLOOR: "150.0.0.0", ARDIACORE_FRAMEWORK: join(dir, "missing.framework"), ARDIACORE_FRAMEWORK_ENGINE: "abc",
    },
  });
  return { dir, write, git, release };
}

const refusal = /error: uncommitted changes in /;
const pastTheGuard = /error: no ArdiaCore framework at .*missing\.framework/;

test("release.sh refuses uncommitted changes to anything the Mac app is built or signed from", () => {
  const { write, git, release } = checkout();
  write("README.md", "edited\n");
  const clean = release();
  assert.match(clean.stderr, pastTheGuard, "a change outside the release inputs doesn't stop a release");
  assert.doesNotMatch(clean.stderr, refusal);
  for (const path of inputs) {
    write(path, "edited\n");
    const { status, stderr } = release();
    assert.notEqual(status, 0, path);
    assert.match(stderr, refusal, path);
    assert.ok(stderr.includes(` M ${path}\n`), `${path} is named: ${stderr}`);
    git("checkout", "--", path);
  }
  write("crates/app/src/untracked.rs", "new\n");
  assert.match(release().stderr, /\?\? crates\/app\/src\/untracked\.rs\n[\s\S]*error: uncommitted changes in /);
});

test("a candidate lists its uncommitted crates and goes on", () => {
  const { write, release } = checkout();
  write("crates/app/src/main.rs", "edited\n");
  const { stderr } = release("--rc");
  assert.match(stderr, /warning: the candidate includes uncommitted changes:\n M crates\/app\/src\/main\.rs\n/);
  assert.match(stderr, pastTheGuard);
});

test("archive.sh refuses an uncommitted toolchain in a build checkout apart from the release's", () => {
  const { dir } = checkout();
  const port = checkout();
  const archive = () => spawnSync("bash", [join(dir, "scripts/release/archive.sh"), join(dir, "dist"), "framework", join(dir, "target"), "0.2.52", "150", "stable", "14"], {
    encoding: "utf8", timeout: 30_000, env: { ...process.env, HOME: dir, GPUI_TREE: port.dir, ARDIA_ARCH: "arm64", GPUI_ALLOW_DIRTY: "" },
  });
  const refused = /error: the GPUI port has uncommitted changes/;
  const clean = archive();
  assert.match(clean.stderr, /error: the port's entitlements/, "a clean build checkout gets past the check");
  assert.doesNotMatch(clean.stderr, refused);
  port.write("rust-toolchain.toml", "edited\n");
  const { status, stderr } = archive();
  assert.notEqual(status, 0);
  assert.match(stderr, / M rust-toolchain\.toml\n/);
  assert.match(stderr, refused);
});

test("a git status that fails stops the release instead of passing for a clean tree", () => {
  const { dir, release } = checkout();
  writeFileSync(join(dir, ".git/index"), "broken");
  const { status, stderr } = release();
  assert.notEqual(status, 0);
  assert.match(stderr, /error: git status failed, so the release inputs can't be shown to be committed/);
  assert.doesNotMatch(stderr, pastTheGuard);
});

test("the guide names every release input", () => {
  const list = /^release_inputs=\((.*)\)$/m.exec(readFileSync(join(root, "scripts/release/release.sh"), "utf8"))[1].split(" ");
  const guide = /a release input \(([^)]*)\) or the version's release notes have uncommitted changes/.exec(readFileSync(join(root, ".agents/guides/releasing-reference.md"), "utf8"))[1];
  assert.deepEqual([...guide.matchAll(/`([^`]+)`/g)].map(([, path]) => path), list);
});
