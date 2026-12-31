import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { changedFiles, plan } from "./plan.mjs";
import "../lib/scratch-git.mjs";

const root = fileURLToPath(new URL("../..", import.meta.url));
const mobileRootCrates = (() => {
  const source = readFileSync(join(root, "scripts/ci/mobile-lock-hash.py"), "utf8");
  const block = /MOBILE_ROOT_CRATES\s*=\s*\(([\s\S]*?)\)/.exec(source)?.[1] ?? "";
  return [...block.matchAll(/"([^"]+)"/g)].map((match) => match[1]);
})();

const lanes = (files, options) => {
  const result = plan(files, options);
  return ["macos", "linux", "windows", "mobile", "web"].filter((name) => result[name]);
};

const desktop = ["macos", "linux", "windows"];
for (const [files, expected] of [
  [["README.md"], []],
  [[".config/sgconfig.yml", "crates/ui/src/lib.rs", "crates/shell-migration/src/lib.rs", "engine/desktop/a.cc", "packaging/cli/a.sh"], desktop],
  [["engine/linux/a.cc", "packaging/nix/packages.json"], ["linux"]],
  [["packaging/windows/a.ps1", "engine/windows/a.cc"], ["windows"]],
  [["packaging/macos/build.sh", ".github/workflows/_os-macos.yml", "scripts/dev/agent/build-folders-lib.mjs", "scripts/perf/desktop/acmark.test.mjs", "scripts/native-popover.test.mjs", "tools/checks/invariants.test.mjs", "tools/checks/ux-invariants.test.mjs"], ["macos"]],
  [["apps/site/server/feedback.ts", "apps/docs/a", "apps/bot/a", "apps/dashboard/a", "apps/vault/a", "infra/lib.sh", "integrations/raycast/a"], ["web"]],
  [["spec/data/tlds.ts", "spec/data/bangList.json"], [...desktop, "mobile", "web"]],
  [["Cargo.toml", "Cargo.lock", "rust-toolchain.toml"], [...desktop, "mobile"]],
  [["omnibox", "browsing", "content-rules", "crypto", "engine-ffi", "flight-recorder", "import-core", "mobile-store", "mobile-sync", "sync-core", "sync-merge", "sync-protocol", "theme"].map((name) => `crates/${name}/src/lib.rs`), [...desktop, "mobile"]],
  [[".github/workflows/_mobile.yml", "scripts/mobile/build-core.sh", "crates/uniffi-bindgen/src/main.rs", "mobile/core/a", "mobile/shared/a", "crates/mobile-ux/src/lib.rs", "crates/import-ffi/src/lib.rs", "apps/android/a", "apps/ios/a"], ["mobile"]],
]) {
  for (const file of files) test(file, () => assert.deepEqual(lanes([file]), expected));
}

test("every crate in MOBILE_ROOT_CRATES selects both iOS and Android", () => {
  assert.ok(mobileRootCrates.length > 0);
  for (const crate of mobileRootCrates) {
    const result = plan([`crates/${crate}/src/lib.rs`]);
    assert.equal(result.mobile, true, crate);
    assert.equal(result.ios, true, crate);
    assert.equal(result.android, true, crate);
  }
});

test("CLI builds cover all native targets without compiling the desktop", () => {
  const files = ["plugins/cli/ts/src/a.ts"];
  assert.equal(plan(files).cli, true);
  assert.equal(plan(files).rust, false);
  assert.deepEqual(lanes(files), []);
});

test("a change to the control socket or to a file the CLI job compares runs the CLI suite", () => {
  const tracked = execFileSync("git", ["-C", root, "ls-files", "crates/app/src"], { encoding: "utf8" }).split("\n");
  const socket = tracked.filter((path) => /^crates\/app\/src\/(coordinator\/)?(control_|ipc)/.test(path));
  for (const path of ["control_protocol.rs", "control_ops/table.rs", "coordinator/control_socket.rs", "ipc.rs", "ipc_wire.rs", "ipc/unix/connection.rs"]) assert.ok(socket.includes(`crates/app/src/${path}`), path);
  const compared = readFileSync(join(root, ".github/actions/cli/action.yml"), "utf8").match(/\bcrates\/[\w./-]+/g);
  assert.ok(compared.length > 0);
  assert.deepEqual([...socket, ...compared].filter((path) => !plan([path]).cli), []);
  assert.equal(plan(["crates/app/src/reconcile.rs", "crates/ui/src/primitives/controls.rs"]).cli, false);
});

test("cargo-deny covers dependency inputs and its own workflows, including on drafts", () => {
  for (const file of [
    "Cargo.lock", "Cargo.toml", "crates/ui/Cargo.toml", "third_party/gpui/gpui/Cargo.toml", ".config/deny.toml",
    ".github/actions/cargo-deny/action.yml", ".github/workflows/ci.yml", ".github/workflows/maintenance.yml", "scripts/ci/plan.mjs",
    ".cargo/config", ".cargo/config.toml", "rust-toolchain.toml",
  ]) {
    assert.equal(plan([file]).deny, true, file);
    assert.equal(plan([file], { draft: true }).deny, true, file);
  }
  for (const file of ["crates/ui/src/lib.rs", "README.md", "plugins/pdf-viewer/engine/Cargo.lock"]) assert.equal(plan([file]).deny, false, file);
  assert.equal(plan([], { full: true }).deny, true);
});

test("phone apps select one native build and shared mobile code selects both", () => {
  for (const files of [[], ["apps/ios/a"], ["apps/android/a"], ["apps/ios/a", "apps/android/a"], ["crates/mobile-store/a"]]) {
    const { ios, android, mobile } = plan(files);
    assert.equal(ios, files.includes("apps/ios/a") || files.includes("crates/mobile-store/a"));
    assert.equal(android, files.includes("apps/android/a") || files.includes("crates/mobile-store/a"));
    assert.equal(mobile, ios || android);
  }
});

test("drafts defer native builds and full-ci enables both mobile builds even without a path match", () => {
  const files = ["apps/android/a", "crates/ui/a"];
  assert.deepEqual(lanes(files, { draft: true }), []);
  assert.deepEqual(lanes(files, { draft: true, full: true }), [...desktop, "mobile", "web"]);
  assert.deepEqual(lanes([], { full: true }), [...desktop, "mobile", "web"]);
  const { ios, android } = plan([], { full: true });
  assert.ok(ios && android);
  assert.equal(plan([], { main: true }).arm64, true);
  assert.equal(plan(["engine/windows/arm64.cc"]).arm64, true);
  assert.equal(plan(["apps/site/a"]).rust, false);
});

test("a rename spanning two lanes reports both paths even with embedded newlines", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "plan-"));
  const original = process.cwd();
  t.after(() => {
    process.chdir(original);
    rmSync(dir, { recursive: true, force: true });
  });
  process.chdir(dir);
  const git = (...args) => execFileSync("git", args, { encoding: "utf8" }).trim();
  git("init", "-q");
  const commit = () => {
    git("add", ".");
    git("-c", "user.email=test@example.com", "-c", "user.name=test", "commit", "-qm", "change");
    return git("rev-parse", "HEAD");
  };
  writeFileSync("old path", "a");
  const before = commit();
  renameSync("old path", "new\npath");
  const sha = commit();
  const both = ["new\npath", "old path"];
  assert.deepEqual(changedFiles({}, before), both);
  assert.deepEqual(changedFiles({ pull_request: { base: { sha: before }, head: { sha } } }), both);
  assert.equal(changedFiles({ before }), null);
});

test("push planning covers replaced pushes and runs everything without a green ancestor", async (t) => {
  const cwd = mkdtempSync(join(tmpdir(), "push-plan-"));
  t.after(() => rmSync(cwd, { recursive: true, force: true }));
  const git = (...args) => execFileSync("git", args, { cwd, encoding: "utf8" }).trim();
  const commit = (file, content = "a") => {
    mkdirSync(dirname(join(cwd, file)), { recursive: true });
    writeFileSync(join(cwd, file), content);
    git("add", file);
    git("-c", "user.name=test", "-c", "user.email=test@example.com", "commit", "-qm", "change");
    return git("rev-parse", "HEAD");
  };
  git("init", "-q", "-b", "main");
  commit("package.json", JSON.stringify({ scripts: { "test:root": "node --test *.test.mjs" } }));
  const macTest = `process.platform === "${"darwin"}"`;
  const green = commit("other.test.mjs", macTest);
  git("switch", "-qc", "side");
  const side = commit("side");
  git("switch", "-q", "main");
  commit("keyboard.test.mjs", macTest);
  commit("crates/engine/src/macos/keyboard_holder.h");
  const replaced = commit("apps/ios/a");
  const head = commit("apps/site/a");
  const event = join(cwd, "event.json");
  const output = join(cwd, "output");
  writeFileSync(event, JSON.stringify({ before: replaced, after: head }));
  writeFileSync(join(cwd, "gh"), `#!/bin/sh
test "$1" = api && test "$2" = 'repos/test/repo/actions/workflows/ci.yml/runs?branch=main&event=push&status=success&per_page=1' || exit 2
echo "$GREEN"
exit "$STATUS"
`, { mode: 0o755 });
  const invoke = (script, vars, ...args) => {
    writeFileSync(output, "");
    const env = {
      ...process.env, PATH: cwd + ":" + process.env.PATH, FULL_CI: "false", ...vars,
      GITHUB_EVENT_NAME: "push", GITHUB_EVENT_PATH: event, GITHUB_OUTPUT: output, GITHUB_SHA: head, GITHUB_REPOSITORY: "test/repo",
    };
    execFileSync(process.execPath, [join(root, "scripts/ci", script), ...args], { cwd, env, stdio: "pipe" });
    return Object.fromEntries(readFileSync(output, "utf8").trim().split("\n").map((line) => line.split("=")));
  };
  const run = (sha, status = 0) => invoke("plan.mjs", { GREEN: sha, STATUS: String(status) });
  await t.test("normal push", () => {
    const result = run(replaced);
    assert.equal(result.web, "true");
    assert.equal(result.mobile, "false");
    assert.equal(result.base_sha, replaced);
  });
  await t.test("replaced iPhone push before a site change", () => {
    const result = run(green);
    assert.equal(result.ios, "true");
    assert.equal(result.web, "true");
    assert.equal(result.android, "false");
    assert.equal(result.base_sha, green);
  });
  await t.test("Mac selectors see earlier changes and run in full without a base", () => {
    for (const [base, expected] of [[green, "true"], [replaced, "false"], ["", "true"], [undefined, "true"]]) {
      assert.equal(invoke("mac-keyboard-needed.mjs", { BASE_SHA: base }).mac, expected);
      assert.equal(invoke("select-root-tests.mjs", { BASE_SHA: base }, "--plan-mac").mac, expected);
    }
  });
  for (const [reason, sha, status] of [
    ["no green run", ""], ["API failure", replaced, 1], ["unreachable commit", "f".repeat(40)], ["non-ancestor", side],
  ]) {
    await t.test(reason, () => {
      const result = run(sha, status);
      for (const key of ["macos", "windows", "linux", "ios", "android", "mobile", "web", "cli", "rust", "deny", "arm64"]) {
        assert.equal(result[key], "true", key);
      }
      assert.equal(result.base_sha, "");
    });
  }
});
