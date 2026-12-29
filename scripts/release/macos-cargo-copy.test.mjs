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
const SCRIPT = join(REPO, ".github/release/macos-cargo-copy.sh");
const { jobs } = YAML.parse(readFileSync(join(REPO, ".github/workflows/release.yml"), "utf8"));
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

  const strangers = { 900: { path: ".github/workflows/windows.yml", event: "push" }, 800: { ...release, event: "pull_request" }, 700: { path: ".github/workflows/release.yml.yml", event: "push" }, 600: undefined };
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

  for (const name of ["build", "intel-build"]) {
    const step = jobs[name].steps.find((entry) => entry.id === "gpui-cache-copy");
    reset();
    listing(one);
    const cold = spawnSync("bash", ["--noprofile", "--norc", "-eo", "pipefail", "-c", step.run], { cwd: REPO, encoding: "utf8", env: env({ FAILS: "repos/o/r/actions/artifacts" }) });
    assert.equal(cold.status, 0, cold.stderr);
    assert.match(cold.stdout, /::warning::.*starts cold/);
    assert.equal(readFileSync(at("output"), "utf8"), "");
  }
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
  const { run: check } = jobs.build.steps.find((entry) => entry.id === "cargo-copy-fresh");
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
    "another workflow's copy": [[aged(5, 1)], { runs: { 500: { path: ".github/workflows/windows.yml", event: "push" } } }],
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

test("both Mac release builds restore, share and trust their own copy the same way", () => {
  const names = new Set();
  const [arm, intel] = ["build", "intel-build"].map((id) => {
    const { env, permissions, steps } = jobs[id];
    assert.deepEqual(permissions, { contents: "read", actions: "read" }, `${id} can list main's copies`);
    const at = (match) => {
      const index = steps.findIndex(match);
      assert.ok(index >= 0, `${id} has no ${match}`);
      return index;
    };
    assert.match(steps[at((step) => step.uses?.startsWith("actions/checkout@"))].with["sparse-checkout"], /^\/\.github\/release\/macos-cargo-copy\.sh$/m);
    const restore = at((step) => step.id === "gpui-cache-copy");
    assert.equal(steps[restore - 1].id, "gpui-cache");
    assert.equal(steps[restore + 1].id, "metal");
    assert.ok(restore < at((step) => step.run?.includes("start_bg dependencies")) && restore < at((step) => step.run?.includes('gpui-cache-times.py" restore')));
    for (const part of ["steps.gpui-cache.outputs.cache-matched-key == ''", "steps.cargo-inputs.outputs.channel != ''"]) assert.ok(steps[restore].if.includes(part));
    const readers = steps.filter((step) => step.env?.MATCHED);
    assert.equal(readers.length, 3);
    for (const step of readers) assert.equal(step.env.MATCHED, "${{ steps.gpui-cache.outputs.cache-matched-key || steps.gpui-cache-copy.outputs.restored }}");
    const fresh = at((step) => step.id === "cargo-copy-fresh");
    const prepare = at((step) => step.id === "prepare-cache");
    assert.equal(fresh + 1, prepare);
    const pack = at((step) => step.id === "cargo-copy");
    for (const before of [at((step) => step.id === "save-gpui-cache"), at((step) => step.name === "Checkout untouched"), at((step) => step.with?.name === "unsigned-${{ env.ARDIA_ARCH }}")]) assert.ok(before < pack);
    assert.equal(steps[fresh].env.MATCHED_KEY, "${{ steps.gpui-cache.outputs.cache-matched-key }}");
    const upload = steps[pack + 1];
    const main = { "needs.preflight.outputs.cache_scope": "true", "needs.preflight.outputs.port_sha": "abc", "github.sha": "abc", "steps.cargo-inputs.outputs.channel": "1.90.0", "steps.engine.outputs.available": "true" };
    const plan = (context, stale) => {
      const known = { ...main, ...context };
      const runs = (index) => Function("success", `return ${steps[index].if.match(/^\$\{\{(.+)\}\}$/)[1].replace(/\b(?:needs|steps|github)\.[\w.-]+/g, (path) => JSON.stringify(known[path] ?? ""))}`)(() => true);
      const checked = runs(fresh);
      if (checked && stale) known["steps.cargo-copy-fresh.outputs.upload"] = "true";
      const prepared = runs(prepare);
      known["steps.prepare-cache.outcome"] = prepared ? "success" : "skipped";
      return { checked, prepared, saved: runs(at((step) => step.id === "save-gpui-cache")), packed: runs(pack) };
    };
    const hit = { "steps.gpui-cache.outputs.cache-hit": "true" };
    assert.deepEqual(plan(hit, false), { checked: true, prepared: false, saved: false, packed: false }, "an exact hit with a fresh copy does nothing");
    assert.deepEqual(plan(hit, true), { checked: true, prepared: true, saved: false, packed: true }, "an exact hit repairs a missing or stale copy");
    assert.deepEqual(plan({}, false), { checked: true, prepared: true, saved: true, packed: false });
    assert.deepEqual(plan({ "steps.gpui-cache-copy.outputs.restored": "true" }, true), { checked: true, prepared: true, saved: true, packed: true }, "a restored copy still refills the Actions cache");
    for (const [why, other] of [["a branch", { "needs.preflight.outputs.cache_scope": "false" }], ["another gpui_ref", { "needs.preflight.outputs.port_sha": "def" }], ["an unknown toolchain", { "steps.cargo-inputs.outputs.channel": "" }]]) {
      assert.deepEqual(plan(other, true), { checked: false, prepared: true, saved: true, packed: false }, `${why} never replaces main's copy`);
      assert.deepEqual(plan({ ...hit, ...other }, true), { checked: false, prepared: false, saved: false, packed: false }, why);
    }
    assert.equal(upload.if, "steps.cargo-copy.outputs.ready == 'true'");
    const { name, path, ...options } = upload.with;
    assert.deepEqual(options, { overwrite: true, "if-no-files-found": "ignore", "compression-level": 0, "retention-days": 7 });
    assert.equal(path, `\${{ runner.temp }}/macos-cargo-copy/${name}`);
    for (const step of [steps[restore], steps[fresh], steps[pack]]) assert.equal(step.env.ARTIFACT, name, "the build restores the copy main uploads");
    for (const step of [steps[restore], steps[fresh]]) assert.equal(step.env.GH_TOKEN, "${{ github.token }}");
    for (const step of [steps[restore], steps[fresh], steps[pack], upload]) assert.equal(step["continue-on-error"], true);
    names.add(name.replace("${{ env.ARDIA_ARCH }}", env.ARDIA_ARCH));
    return [steps[restore], steps[fresh], steps[pack], upload];
  });
  assert.deepEqual(arm, intel);
  const inputs = "${{ steps.cargo-inputs.outputs.channel }}-${{ steps.xcode.outputs.build }}.tar.zst";
  assert.deepEqual([...names], [`macos-arm64-release-cargo-${inputs}`, `macos-x86_64-release-cargo-${inputs}`], "neither CPU unpacks the other's target");
});
