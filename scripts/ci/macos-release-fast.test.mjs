import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { STUCK } from "../lib/stuck.mjs";
import { testFolder } from "../lib/test-folder.mjs";
import { workflows } from "./workflows.mjs";

const root = fileURLToPath(new URL("../..", import.meta.url));
const { jobs } = workflows["_os-macos"];
const UX = "scripts/ci/desktop.sh macos-ux ";
const runs = (job) => job.steps.map((step) => step.run ?? "").join("\n");

test("the UI invariants run beside signing, on the app the build made", () => {
  assert.deepEqual(Object.keys(jobs).filter((id) => runs(jobs[id]).includes(UX)), ["ux"]);
  assert.equal(jobs.ux.needs, "build");
  assert.equal(jobs.ux.if, "inputs.mode == 'release'");
  assert.equal(jobs.ux["runs-on"], "macos-26");
  for (const id of ["sign", "test"]) assert.ok(![jobs[id].needs].flat().includes("ux"), id + " waits for the invariants");
  const { steps } = jobs.ux;
  const download = steps.findIndex((step) => step.with?.name === "unsigned-macos-arm64");
  const unpack = steps.findIndex((step) => step.run?.startsWith('python3 -I scripts/release/unpack-build.py unsigned/archive.tar "$DIST" "$VERSION"\n'));
  const check = steps.findIndex((step) => step.run?.startsWith(UX + '"$DIST/Ardia.xcarchive/Products/Applications/Ardia.app" '));
  assert.ok(download > 0 && download < unpack && unpack < check);
  assert.equal(jobs.ux.env.DIST, "dist/${{ inputs.version }}");
});

test("a failed invariant still fails the macOS lane, and the job never sees a secret", () => {
  assert.equal(jobs.ux["continue-on-error"], undefined);
  for (const step of jobs.ux.steps) {
    assert.equal(step["continue-on-error"], undefined);
    assert.equal(step.if, undefined);
  }
  assert.doesNotMatch(JSON.stringify(jobs.ux), /secrets\.|signing\.sh/);
  const { macos, publish } = workflows.release.jobs;
  assert.equal(macos.uses, "./.github/workflows/_os-macos.yml");
  assert.ok([publish.needs].flat().includes("macos"));
});

test("the signed app keeps its package, launch and Sparkle checks", () => {
  for (const script of ["check-packages.sh", "launch-check.sh", "check-sparkle.sh"]) assert.ok(runs(jobs.test).includes("scripts/release/" + script), script);
  assert.doesNotMatch(readFileSync(join(root, "scripts/release/release.sh"), "utf8") + JSON.stringify(jobs), /APPCAST_DELTA_SKIP/, "every delta is applied before it ships");
});

function packaging(version) {
  const dir = testFolder("release-fast-");
  for (const path of ["bin", "log", "scripts/lib", "scripts/release", "engine", "apps/site/src/content/release-notes"]) mkdirSync(join(dir, path), { recursive: true });
  for (const path of ["release/release.sh", "lib/releases.sh", "lib/paths.sh", "lib/launchservices.sh", "release/lib.sh"]) copyFileSync(join(root, "scripts", path), join(dir, "scripts", path));
  const stub = (path, ...body) => writeFileSync(join(dir, path), "#!/usr/bin/env bash\nset -eu\n" + body.join("\n") + "\n", { mode: 0o755 });
  const sha = "a".repeat(40);
  const dist = join(dir, "dist", version + "-rc");
  mkdirSync(join(dist, "export/Ardia.app/Contents/Frameworks/Chromium Framework.framework"), { recursive: true });
  writeFileSync(join(dist, "provenance.txt"), "gpui port " + sha + "\n");
  writeFileSync(join(dir, "key"), "fixture");
  writeFileSync(join(dir, "scripts/release/ed25519.swift"), "");
  writeFileSync(join(dir, "scripts/release/appcast.py"), "import sys\nfor build in range(int(sys.argv[4])):\n    print(f'{build} https://example.invalid/{build}.zip 1 sig')\n");
  stub("bin/node", 'while [ $# -gt 0 ]; do case "$1" in --values-out) printf "release_build=150\\nmin_macos=14\\n" > "$2" ;; --feed-out) echo feed > "$2" ;; esac; shift; done');
  stub("bin/git", 'if [ "$3" = show ]; then echo "abc engine-abc hash"; fi');
  stub("bin/plutil", "echo gpui");
  stub("bin/security", 'echo "1) ABC Developer ID Application"');
  stub("bin/xcrun", ":");
  stub("bin/curl", 'while [ "$1" != -o ]; do shift; done', 'echo zip > "$2"', 'echo "${3##*/}" >> "$LOG/curl"');
  stub("bin/swiftc", 'while [ "$1" != -o ]; do shift; done', 'if [ "${FAIL_SWIFT:-0}" = 0 ]; then echo verifier > "$2"; fi', 'touch "$LOG/verifier"', '[ -f "$2" ]');
  stub("engine/engine-key.sh", "echo abc");
  stub("scripts/release/engine-checks.sh", "port_build_matches() { :; }", "chromium_version_of() { echo 150.0.0.0; }", "committed_chromium_matches() { :; }");
  stub("scripts/release/sparkle.sh", 'touch "$LOG/sparkle"', 'echo "$LOG"');
  stub("scripts/release/notarize.sh", 'until [ -f "$LOG/sparkle" ] && { [ -f "$LOG/verifier" ] || [ "${APPCAST_DELTAS:-}" = 0 ]; }; do [ -d "$LOG" ] || exit 1; sleep 0.05; done', 'echo ready > "$LOG/notarized"');
  stub("scripts/release/package.sh", 'echo signed > "$1/Ardia-$2.zip"');
  stub("scripts/release/notes.sh", "echo notes");
  stub("scripts/release/appcast.sh", 'echo "${APPCAST_ED25519:-none}" > "$LOG/appcast"', 'if [ -n "${APPCAST_ED25519:-}" ]; then grep -qx verifier "$APPCAST_ED25519"; fi', 'echo feed > "$1/appcast.xml"');
  const log = (name) => (existsSync(join(dir, "log", name)) ? readFileSync(join(dir, "log", name), "utf8").trim() : "");
  const result = (env = {}) => spawnSync("bash", [join(dir, "scripts/release/release.sh"), version, "--rc", "--phase", "package"], {
    encoding: "utf8", timeout: STUCK,
    env: {
      PATH: join(dir, "bin") + ":" + process.env.PATH, HOME: dir, LOG: join(dir, "log"), GPUI_PORT_SHA: sha, RELEASE_ENGINE_FLOOR: "150.0.0.0",
      SPARKLE_KEY_FILE: join(dir, "key"), RELEASE_SKIP_DMG: "1", ARDIA_ARCH: "arm64", ARDIA_LSREGISTER: "/nonexistent", ...env,
    },
  });
  return { result, log };
}

test("Sparkle's tools and the signature verifier are ready before Apple answers", () => {
  const { result, log } = packaging("0.2.52-nightly.1");
  const { status, stdout, stderr } = result();
  assert.equal(status, 0, stdout + stderr);
  assert.equal(log("notarized"), "ready");
  assert.match(log("appcast"), /\/ed25519$/);
});

test("a nightly fetches the one zip its delta needs, a stable three", () => {
  for (const [version, env, count] of [["0.2.52-nightly.1", {}, 1], ["0.2.52", {}, 3], ["0.2.52-nightly.1", { APPCAST_DELTAS: "" }, 1], ["0.2.52", { APPCAST_DELTAS: "" }, 3], ["0.2.52-nightly.1", { APPCAST_DELTAS: "2" }, 2]]) {
    const { result, log } = packaging(version);
    const { status, stdout, stderr } = result(env);
    assert.equal(status, 0, stdout + stderr);
    assert.equal(log("curl").split("\n").filter(Boolean).length, count, version);
  }
});

test("a verifier that doesn't compile early is left to appcast.sh, which fails closed", () => {
  const { result, log } = packaging("0.2.52-nightly.1");
  const { status, stdout, stderr } = result({ FAIL_SWIFT: "1" });
  assert.equal(status, 0, stdout + stderr);
  assert.equal(log("appcast"), "none");
});

test("the sign job hands release.sh the repository's APPCAST_DELTAS, so 0 turns deltas off", () => {
  const sign = jobs.sign.steps.filter((step) => step.run?.includes('release.sh "$VERSION" --phase sign'));
  assert.equal(sign.length, 1);
  assert.equal(sign[0].env.APPCAST_DELTAS, "${{ vars.APPCAST_DELTAS }}");
});

test("with deltas off, release.sh fetches no earlier zip and compiles no verifier", () => {
  for (const version of ["0.2.52-nightly.1", "0.2.52"]) {
    const { result, log } = packaging(version);
    const { status, stdout, stderr } = result({ APPCAST_DELTAS: "0" });
    assert.equal(status, 0, stdout + stderr);
    assert.equal(log("notarized"), "ready", "Sparkle's tools still arrive during notarization");
    assert.deepEqual([log("curl"), log("appcast")], ["", "none"]);
  }
});

test("with deltas off, appcast.sh signs the zip alone and check-sparkle.sh passes it", () => {
  const dir = testFolder("release-no-deltas-");
  const dist = join(dir, "dist");
  for (const path of ["bin", "sparkle", "dist/export/Ardia.app/Contents"]) mkdirSync(join(dir, path), { recursive: true });
  const stub = (path, body) => writeFileSync(join(dir, path), "#!/usr/bin/env bash\nset -eu\n" + body + "\n", { mode: 0o755 });
  const item = (version, build, url, length) => `<item><title>${version}</title><sparkle:version>${build}</sparkle:version><sparkle:shortVersionString>${version}</sparkle:shortVersionString><enclosure url="${url}" length="${length}" type="application/octet-stream" sparkle:edSignature="${"A".repeat(86)}=="/></item>\n`;
  const feed = (items) => `<?xml version="1.0"?>\n<rss xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle" version="2.0">\n<channel>\n<title>Ardia</title>\n${items}</channel>\n</rss>\n`;
  const releases = "https://github.com/ardia-browser/ardia/releases/download";
  writeFileSync(join(dir, "base.xml"), feed(item("0.3.0", 22, `${releases}/v0.3.0/Ardia-0.3.0.zip`, 9)));
  writeFileSync(join(dir, "built.xml"), feed(item("0.3.1", 25, `${releases}/v0.3.1/Ardia-0.3.1.zip`, 6)));
  writeFileSync(join(dir, "body.md"), "Notes.\n");
  writeFileSync(join(dir, "key"), "key");
  writeFileSync(join(dist, "Ardia-0.3.1.zip"), "signed");
  writeFileSync(join(dist, "export/Ardia.app/Contents/Info.plist"), '<?xml version="1.0"?>\n<plist version="1.0"><dict><key>CFBundleVersion</key><string>25</string></dict></plist>\n');
  stub("sparkle/generate_appcast", 'echo "$*" >> "$DIR/generated"\nwhile [ "$1" != -o ]; do shift; done\ncp "$DIR/built.xml" "$2"');
  stub("sparkle/BinaryDelta", 'touch "$DIR/delta-built"');
  stub("bin/curl", 'touch "$DIR/fetched"');
  stub("bin/swiftc", 'while [ "$1" != -o ]; do shift; done\nprintf "#!/bin/sh\\n" > "$2"\nchmod +x "$2"');
  stub("bin/plutil", "echo key");
  stub("bin/stat", 'wc -c < "$3" | tr -d " "');
  const env = { ...process.env, PATH: join(dir, "bin") + ":" + process.env.PATH, DIR: dir, SPARKLE_BIN: join(dir, "sparkle"), SPARKLE_KEY_FILE: join(dir, "key"), ARDIA_ARCH: "arm64", ARDIA_LSREGISTER: "/nonexistent", APPCAST_DELTAS: "0", GITHUB_ACTIONS: "", GITHUB_STEP_SUMMARY: "" };
  const run = (script, ...args) => spawnSync("bash", [join(root, "scripts/release", script), ...args], { encoding: "utf8", timeout: STUCK, env });
  const appcast = run("appcast.sh", dist, "0.3.1", "Headline", join(dir, "body.md"), join(dir, "base.xml"));
  assert.equal(appcast.status, 0, appcast.stdout + appcast.stderr);
  assert.match(appcast.stderr, /APPCAST_DELTAS=0: 0\.3\.1 ships without Sparkle deltas/);
  assert.match(readFileSync(join(dir, "generated"), "utf8"), /--maximum-deltas 0 /);
  for (const name of ["delta-built", "fetched"]) assert.ok(!existsSync(join(dir, name)), name);
  const checked = run("check-sparkle.sh", dist, "0.3.1");
  assert.equal(checked.status, 0, checked.stdout + checked.stderr);
  assert.match(checked.stdout, /PASS {2}Ardia-0\.3\.1\.zip is signed[\s\S]*PASS {2}0 delta\(s\) signed/);
});
