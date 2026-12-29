import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { requirePackage } from "../lib/packages.cjs";
import "../lib/scratch-git.mjs";
import { testFolder } from "../lib/test-folder.mjs";

const YAML = requirePackage("yaml");
const REPO = fileURLToPath(new URL("../../", import.meta.url));
const SCRIPT = join(REPO, "scripts/release/macos-cargo-copy.sh");
const { jobs } = YAML.parse(readFileSync(join(REPO, ".github/workflows/_os-macos.yml"), "utf8"));
const ARTIFACT = "macos-arm64-release-cargo-1.90.0-27A1.tar.zst";
const release = { path: ".github/workflows/release.yml", event: "workflow_dispatch" };
const missing = ["zstd", "unzip", "jq", "python3"].find((tool) => spawnSync("bash", ["--norc", "-c", `command -v ${tool}`]).status !== 0);
const needsTools = { skip: missing && `requires ${missing}` };

function scratch() {
  const dir = testFolder("macos-cargo-copy-");
  const at = (...parts) => join(dir, ...parts);
  const put = (path, body) => {
    mkdirSync(dirname(at(path)), { recursive: true });
    writeFileSync(at(path), body);
  };
  const sh = (name, body) => {
    mkdirSync(at("bin"), { recursive: true });
    writeFileSync(at("bin", name), `#!/bin/bash\n${body}\n`, { mode: 0o755 });
  };
  sh("timeout", 'shift; exec "$@"');
  sh("gh", `echo "$2" >> "$LOG"
case $2 in "\${FAILS:-none}"*) echo "HTTP 502" >&2; exit 1 ;; esac
case $2 in
  */actions/runs/*) jq -er ".[\\"\${2##*/}\\"] | $4" "$RUNS" ;;
  */contents/*) jq -er ".[\\"\${2##*ref=}\\"] | $4" "$LOCKS" ;;
  *) jq -r "$4" "$LIST" ;;
esac`);
  sh("curl", `while [ $# -gt 1 ]; do case $1 in -r) range=$2; shift ;; -o) out=$2; shift ;; -w) url=1; shift ;; esac; shift; done
if [ -n "\${url:-}" ]; then echo "$1" >> "$LOG"; printf https://blob.test/copy; exit; fi
[ "$1" = https://blob.test/copy ] || exit 9
[ "\${range%%-*}" = 0 ] && sleep 0.3
if [ "\${range%%-*}" != 0 ] && [ -n "\${LOSES:-}" ]; then exit 22; fi
tail -c "+$((\${range%%-*} + 1))" "$BODY" | head -c "$((\${range#*-} - \${range%%-*} + 1))" > "$out"`);
  const env = (more = {}) => ({
    ...process.env, PATH: `${at("bin")}:${process.env.PATH}`, HOME: at("home"), RUNNER_TEMP: at("temp"), GPUI_TARGET_DIR: at("ws/.gpui-target"), GPUI_TREE: at("tree"),
    GITHUB_REPOSITORY: "o/r", GITHUB_API_URL: "https://api.test", GITHUB_OUTPUT: at("output"), GH_TOKEN: "t", ARTIFACT, LOG: at("log"), LIST: at("list.json"), RUNS: at("runs.json"),
    LOCKS: at("locks.json"), BODY: at("copy.zip"), ...more,
  });
  const reset = () => {
    for (const path of ["home", "ws", "temp"]) {
      rmSync(at(path), { recursive: true, force: true });
      mkdirSync(at(path), { recursive: true });
    }
    for (const path of ["log", "output"]) writeFileSync(at(path), "");
  };
  const listing = (artifacts, runs = {}, locks = {}) => {
    writeFileSync(at("list.json"), typeof artifacts === "string" ? artifacts : JSON.stringify({ artifacts }));
    const entries = typeof artifacts === "string" ? [] : artifacts;
    writeFileSync(at("runs.json"), JSON.stringify({ ...Object.fromEntries(entries.map((entry) => [entry.workflow_run.id, release])), ...runs }));
    writeFileSync(at("locks.json"), JSON.stringify(locks));
  };
  const asked = () => readFileSync(at("log"), "utf8").trim().split("\n").filter(Boolean).map((url) => url.replace(/^.*o\/r\//, ""));
  return { dir, at, put, env, reset, listing, asked };
}

const copy = (id, created_at, from = {}, more = {}) => ({
  id, size_in_bytes: 0, expired: false, created_at, workflow_run: { id: id * 100, head_sha: `sha${id}`, head_branch: "main", repository_id: 1, head_repository_id: 1, ...from }, ...more,
});
const must = (run) => {
  assert.equal(run.status, 0, `${run.stdout}${run.stderr}`);
  return run.stdout;
};
const zip = (cwd, archive) => must(spawnSync("python3", ["-I", "-c", "import sys, zipfile\nwith zipfile.ZipFile('copy.zip', 'w', zipfile.ZIP_STORED) as z: z.write(sys.argv[1], sys.argv[2])", archive, ARTIFACT], { cwd, encoding: "utf8" }));

test("a missing Cargo cache comes from main's newest release.yml copy and a broken or foreign one leaves nothing", needsTools, () => {
  const { dir, at, put, env, reset, listing, asked } = scratch();
  const run = (command, more) => spawnSync("bash", ["--norc", SCRIPT, command], { cwd: dir, encoding: "utf8", env: env(more) });
  reset();
  const marker = randomBytes(40000);
  const files = { "ws/.gpui-target/release/marker": marker, "home/.cargo/registry/index/a/i": "index", "home/.cargo/registry/cache/a/c.crate": "crate", "home/.cargo/git/db/d/HEAD": "ref" };
  for (const [path, body] of Object.entries(files)) put(path, body);
  put("home/.cargo/credentials.toml", "secret");
  const list = (packed) => must(spawnSync("bash", ["--norc", "-c", 'zstd -dcq "$1" | tar -tf -', "_", packed], { encoding: "utf8" }));
  const { mtimeNs } = statSync(at("ws/.gpui-target/release/marker"), { bigint: true });
  must(run("pack"));
  const packed = at("temp/macos-cargo-copy", ARTIFACT);
  const members = list(packed);
  for (const path of Object.keys(files)) assert.ok(members.includes(path.replace(/^(ws|home)\//, "")), path);
  assert.doesNotMatch(members, /credentials/);
  zip(dir, packed);
  const size = statSync(at("copy.zip")).size;
  reset();
  put("ws/.gpui-target/marker", "main");
  must(run("pack"));
  assert.deepEqual(list(packed).trim().split("\n").sort(), [".gpui-target/", ".gpui-target/marker"], "a home folder without Cargo folders packs only the target");
  const fetch = (artifacts, { runs, ...more } = {}) => {
    reset();
    listing(typeof artifacts === "string" ? artifacts : artifacts.map((entry) => ({ ...entry, size_in_bytes: statSync(more.BODY ?? at("copy.zip")).size })), runs);
    const result = run("fetch", more);
    assert.deepEqual(readdirSync(at("temp")), [], "nothing is left in the runner's temp folder");
    const restored = readFileSync(at("output"), "utf8") === "restored=true\n";
    assert.equal(existsSync(at("ws/.gpui-target")), restored, result.stdout + result.stderr);
    return { status: result.status, restored, asked: asked(), out: result.stdout + result.stderr };
  };
  assert.ok(size > 40000);
  const good = fetch([copy(4, "2026-12-26T09:00:00Z"), copy(5, "2026-12-26T11:00:00Z"), copy(6, "2026-12-26T12:00:00Z", { head_repository_id: 2 }), copy(7, "2026-12-26T13:00:00Z", { head_branch: "topic" }), copy(8, "2026-12-26T14:00:00Z", {}, { expired: true })]);
  assert.deepEqual([good.status, good.restored], [0, true], good.out);
  assert.deepEqual(good.asked, [`actions/artifacts?name=${ARTIFACT}&per_page=30`, "actions/runs/500", "actions/artifacts/5/zip"]);
  for (const [path, body] of Object.entries(files)) assert.deepEqual(readFileSync(at(path)), Buffer.from(body), path);
  assert.equal(statSync(at("ws/.gpui-target/release/marker"), { bigint: true }).mtimeNs, mtimeNs, "Cargo compares modification times");

  const strangers = { 900: { path: ".github/workflows/ci.yml", event: "push" }, 800: { ...release, event: "pull_request" }, 700: { path: ".github/workflows/release.yml.yml", event: "push" }, 600: undefined };
  const theirs = [6, 7, 8, 9].map((id) => copy(id, `2026-12-26T1${id}:00:00Z`));
  const older = fetch([copy(5, "2026-12-26T11:00:00Z"), ...theirs], { runs: { ...strangers, 500: { path: `${release.path}@main`, event: "push" } } });
  assert.deepEqual([older.status, older.restored, older.asked.slice(1)], [0, true, ["actions/runs/900", "actions/runs/800", "actions/runs/700", "actions/runs/600", "actions/runs/500", "actions/artifacts/5/zip"]], older.out);
  for (const [why, artifacts, runs] of [["no copy", []], ["a fork's", [copy(6, "2026-12-26T12:00:00Z", { head_repository_id: 2 })]], ["other workflows'", theirs, strangers]]) {
    const none = fetch(artifacts, { runs });
    assert.deepEqual([none.status, none.restored], [0, false], `${why}: ${none.out}`);
  }

  const evil = (name, body) => {
    must(spawnSync("python3", ["-I", "-c", `import io, os, sys, tarfile
def add(name, **more):
    entry = tarfile.TarInfo(name)
    entry.size = 1 if not more else 0
    for key, value in more.items(): setattr(entry, key, value)
    tar.addfile(entry, io.BytesIO(os.urandom(1)))
with tarfile.open(sys.argv[1], "w") as tar:
${body.split("\n").map((line) => `    ${line}`).join("\n")}`, at("evil.tar")], { encoding: "utf8" }));
    must(spawnSync("zstd", ["-qf", at("evil.tar"), "-o", at("evil.tar.zst")], { encoding: "utf8" }));
    mkdirSync(at(name));
    zip(at(name), at("evil.tar.zst"));
    return at(name, "copy.zip");
  };
  const one = [copy(5, "2026-12-26T11:00:00Z")];
  const target = 'add(".gpui-target/marker")';
  writeFileSync(at("cut.zip"), readFileSync(at("copy.zip")).subarray(0, size - 5000));
  const broken = {
    "a lost part": { LOSES: "1" },
    "a cut archive": { BODY: at("cut.zip") },
    "a failed list": { FAILS: "repos/o/r/actions/artifacts" },
    "a file elsewhere in the home folder": { BODY: evil("home-file", `${target}\nadd(".cargo/config.toml")`) },
    "a linked registry": { BODY: evil("linked", `${target}\nadd(".cargo/registry/index", type=tarfile.SYMTYPE, linkname="/tmp")`) },
    "a linked target": { BODY: evil("linked-target", 'add(".gpui-target", type=tarfile.SYMTYPE, linkname="/tmp")') },
    "no target": { BODY: evil("no-target", 'add(".cargo/git/db/x")') },
  };
  for (const [why, more] of Object.entries(broken)) {
    const result = fetch(one, more);
    assert.notEqual(result.status, 0, `${why}: ${result.out}`);
    assert.deepEqual([result.restored, readdirSync(at("home"))], [false, []], why);
  }
  assert.notEqual(fetch("<html>gateway timeout</html>").status, 0);
  fetch(one, { BODY: evil("escape", `${target}\nadd(".gpui-target/../../../escaped")`) });
  assert.ok(!existsSync(at("escaped")) && !existsSync(at("temp/escaped")));

});

test("a main release uploads another copy unless a cache matched and the newest copy is under 6 hours old with the same Cargo.lock", needsTools, () => {
  const { at, put, env, reset, listing, asked } = scratch();
  put("tree/Cargo.lock", "version = 4\n");
  const git = (...args) => must(spawnSync("git", ["-c", "user.name=t", "-c", "user.email=t@example.com", ...args], { cwd: at("tree"), encoding: "utf8" })).trim();
  git("init", "-q");
  git("add", "Cargo.lock");
  git("commit", "-qm", "lock");
  const sha = git("rev-parse", "HEAD:Cargo.lock");
  const aged = (id, hours, ...more) => copy(id, new Date(Date.now() - hours * 3600000).toISOString().replace(/\.\d+Z$/, "Z"), ...more);
  const check = 'scripts/release/macos-cargo-copy.sh copy-is-fresh || echo upload=true >> "$GITHUB_OUTPUT"';
  const uploads = (artifacts, { runs, locks = {}, ...more } = {}) => {
    reset();
    listing(artifacts, runs, { sha4: { sha }, sha5: { sha }, ...locks });
    const run = spawnSync("bash", ["--noprofile", "--norc", "-eo", "pipefail", "-c", check], { cwd: REPO, encoding: "utf8", env: env({ MATCHED_KEY: "gpui-release-target", GITHUB_EVENT_NAME: "workflow_dispatch", ...more }) });
    assert.equal(run.status, 0, run.stdout + run.stderr);
    const ready = readFileSync(at("output"), "utf8") === "upload=true\n";
    return { ready, asked: asked(), out: run.stdout + run.stderr };
  };
  const fresh = uploads([aged(4, 9), aged(5, 5.9)]);
  assert.equal(fresh.ready, false, fresh.out);
  assert.deepEqual(fresh.asked, [`actions/artifacts?name=${ARTIFACT}&per_page=30`, "actions/runs/500", "contents/Cargo.lock?ref=sha5"]);
  const missed = uploads([aged(5, 1)], { MATCHED_KEY: "" });
  assert.deepEqual([missed.ready, missed.asked], [true, []], "a missed cache uploads without asking");
  const other = { sha5: { sha: "0".repeat(40) } };
  const refreshed = {
    "no copy": [[]],
    "a stale copy": [[aged(5, 6)]],
    "an expired copy": [[aged(5, 1, {}, { expired: true })]],
    "a branch's copy": [[aged(5, 1, { head_branch: "topic" })]],
    "a fork's copy": [[aged(5, 1, { head_repository_id: 2 })]],
    "another workflow's copy": [[aged(5, 1)], { runs: { 500: { path: ".github/workflows/ci.yml", event: "push" } } }],
    "another Cargo.lock": [[aged(5, 1)], { locks: other }],
    "another Cargo.lock over an older match": [[aged(4, 2), aged(5, 1)], { locks: other }],
    "a failed list": [[aged(5, 1)], { FAILS: "repos/o/r/actions/artifacts" }],
    "a failed run lookup over an older match": [[aged(4, 2), aged(5, 1)], { FAILS: "repos/o/r/actions/runs/500" }],
    "a failed Cargo.lock lookup": [[aged(5, 1)], { FAILS: "repos/o/r/contents" }],
    "no readable Cargo.lock on either side": [[aged(5, 1)], { FAILS: "repos/o/r/contents", GPUI_TREE: at("ws") }],
    "a list that isn't JSON": ["<html>gateway timeout</html>"],
  };
  for (const [why, [artifacts, more]] of Object.entries(refreshed)) {
    const run = uploads(artifacts, more);
    assert.equal(run.ready, true, `${why}: ${run.out}`);
  }
});

test("both Mac architectures use the shared workspace cache and only save from main", () => {
  const { steps, strategy } = jobs.build;
  assert.ok(strategy.matrix.cpu.includes('["arm64", "x64"]'));
  const restore = steps.findIndex((step) => step.uses === "./.github/actions/rust-env");
  const build = steps.findIndex((step) => step.run?.includes("--phase build"));
  const save = steps.findIndex((step) => step.uses === "./.github/actions/rust-cache-save");
  assert.ok(restore > 0 && restore < build && build < save);
  assert.equal(steps[restore].with.lock_hash, "${{ hashFiles('Cargo.lock') }}");
  assert.equal(steps[save].if, "github.ref == 'refs/heads/main' && github.event_name != 'pull_request'");
  for (const key of ["key_prefix", "lock", "save", "main_scope"]) assert.equal(steps[save].with[key], "${{ steps.rust.outputs." + key + " }}");
});
