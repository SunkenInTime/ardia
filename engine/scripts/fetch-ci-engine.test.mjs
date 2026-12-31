import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import { spawn, spawnSync } from "node:child_process";
import { chmodSync, cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { endGroup } from "../../scripts/lib/end-group.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const script = join(here, "fetch-ci-engine.sh");
const HEAD = "a".repeat(40);
const KEY = "b".repeat(40);
const RUN = 50472769997;

const FAKE_GH = `#!/usr/bin/env bash
set -euo pipefail
fixtures=$FAKE_GH_DIR
echo "$*" >>"$fixtures/calls.log"
case "$1 $2" in
  "auth status") echo "API rate limit exceeded for user ID 1." >&2; exit 1 ;;
  "auth token") echo secret-token ;;
  "api repos/"*)
    [ -f "$fixtures/artifact.txt" ] || { echo "HTTP 404: Not Found" >&2; exit 1; }
    cat "$fixtures/artifact.txt" ;;
  "run view")
    [ -f "$fixtures/run-$3.json" ] || { echo "HTTP 404: Not Found" >&2; exit 1; }
    cat "$fixtures/run-$3.json" ;;
  "run download")
    id=$3 name="" dir=""
    shift 3
    while [ $# -gt 0 ]; do
      case "$1" in
        -n) name=$2; shift 2 ;;
        -D) dir=$2; shift 2 ;;
        *) shift ;;
      esac
    done
    [ -d "$fixtures/artifacts/$id/$name" ] || { echo "no artifact matches any of the names or patterns provided" >&2; exit 1; }
    mkdir -p "$dir" && cp -R "$fixtures/artifacts/$id/$name/." "$dir/" ;;
  "release view")
    [ -f "$fixtures/release-$3/assets.txt" ] || { echo "release not found" >&2; exit 1; }
    cat "$fixtures/release-$3/assets.txt" ;;
  "release download")
    tag=$3 pattern="" dir=""
    shift 3
    while [ $# -gt 0 ]; do
      case "$1" in
        -p) pattern=$2; shift 2 ;;
        -D) dir=$2; shift 2 ;;
        *) shift ;;
      esac
    done
    cp "$fixtures/release-$tag/$pattern" "$dir/" ;;
  *) echo "fake gh: unexpected $*" >&2; exit 2 ;;
esac
`;

const sha256 = (file) => createHash("sha256").update(readFileSync(file)).digest("hex");

function lab() {
  const dir = mkdtempSync(join(tmpdir(), "fetch-ci-engine-test-"));
  const bin = join(dir, "bin");
  const fixtures = join(dir, "fixtures");
  mkdirSync(bin, { recursive: true });
  mkdirSync(fixtures, { recursive: true });
  writeFileSync(join(bin, "gh"), FAKE_GH);
  chmodSync(join(bin, "gh"), 0o755);
  const fetch = (...args) => spawnSync("bash", [script, ...args], {
    encoding: "utf8", timeout: 60_000,
    env: { ...process.env, PATH: `${bin}:${process.env.PATH}`, FAKE_GH_DIR: fixtures, XDG_CACHE_HOME: join(dir, "cache"), TMPDIR: join(dir, "tmp") },
  });
  mkdirSync(join(dir, "tmp"));
  return { dir, fixtures, fetch, cleanup: () => rmSync(dir, { recursive: true, force: true }) };
}

function engineTar(dir, name) {
  const stage = join(dir, `stage-${name}`);
  mkdirSync(join(stage, "Chromium Framework.framework/Resources"), { recursive: true });
  writeFileSync(join(stage, "Chromium Framework.framework/Resources/Info.plist"), `engine ${name}`);
  const out = join(dir, name);
  const r = spawnSync("tar", ["-cJf", out, "-C", stage, "Chromium Framework.framework"], { encoding: "utf8" });
  assert.equal(r.status, 0, r.stderr);
  return out;
}

function engineZip(dir, name) {
  const out = join(dir, name);
  const r = spawnSync("python3", ["-I", "-c", "import sys, zipfile\nwith zipfile.ZipFile(sys.argv[1], 'w') as z: z.writestr('chrome-win/chrome.exe', 'engine')", out], { encoding: "utf8" });
  assert.equal(r.status, 0, r.stderr);
  return out;
}

function dispatchRun(l, { id = RUN, workflowName = "Engine CI", event = "workflow_dispatch", attempt = 2 } = {}) {
  writeFileSync(join(l.fixtures, `run-${id}.json`), JSON.stringify({ workflowName, event, headSha: HEAD, headBranch: "perf/cold", attempt }));
}

function devArtifact(l, platform, { id = RUN, tamper = false, checksum = true, extra = null } = {}) {
  const folder = join(l.fixtures, "artifacts", String(id), `engine-dev-${platform}`);
  mkdirSync(folder, { recursive: true });
  writeFileSync(join(folder, "engine-key"), `${KEY}\n`);
  let archive;
  if (platform === "win-x64") {
    archive = engineZip(folder, "ardia-chromium-win-x64.zip");
    if (checksum) writeFileSync(join(folder, "SHA256SUMS"), `${sha256(archive)}  ardia-chromium-win-x64.zip\n`);
  } else {
    const name = platform === "mac-arm64" ? `ArdiaCore-${KEY.slice(0, 12)}.tar.xz` : `ArdiaCore-${KEY.slice(0, 12)}-linux-x64.tar.xz`;
    archive = engineTar(l.dir, name);
    cpSync(archive, join(folder, name));
    archive = join(folder, name);
    if (checksum) writeFileSync(join(folder, `${name}.sha256`), `${sha256(archive)}  ${name}\n`);
    const symbols = name.replace(".tar.xz", "-symbols.tar.xz");
    writeFileSync(join(folder, symbols), "symbols");
    writeFileSync(join(folder, `${symbols}.sha256`), `${createHash("sha256").update("symbols").digest("hex")}  ${symbols}\n`);
    if (platform === "mac-arm64") writeFileSync(join(folder, `ArdiaCore-${KEY.slice(0, 12)}-uuids.txt`), "uuids");
  }
  if (tamper) writeFileSync(archive, "tampered");
  if (extra) extra(folder);
  return folder;
}

test("--help documents --run, --out and the repository --run reads", () => {
  const r = spawnSync("bash", [script, "--help"], { encoding: "utf8" });
  assert.equal(r.status, 0, r.stderr);
  assert.match(r.stdout, /--run <id>/);
  assert.match(r.stdout, /--out <dir>/);
  assert.match(r.stdout, /engine-dev-<platform>/);
  assert.match(r.stdout, /ARDIA_CI_REPO/);
});

test("--pr and --run are one or the other, and --run wants a run id", () => {
  const l = lab();
  try {
    for (const [args, message] of [
      [["--pr", "12", "--run", String(RUN)], /--pr and --run name different builds/],
      [["--platform", "linux-x64"], /--pr <number> or --run <id> is required/],
      [["--run", "abc", "--platform", "linux-x64"], /--run <id> wants an Actions run id/],
      [["--run", String(RUN), "--platform", "win-x64", "--install"], /--install is for mac-arm64 only/],
      [["--run", String(RUN), "--platform", "mac-x64"], /--platform must be/],
    ]) {
      const r = l.fetch(...args);
      assert.equal(r.status, 1, `${args.join(" ")}: ${r.stderr}`);
      assert.match(r.stderr, message);
    }
    assert.ok(!existsSync(join(l.fixtures, "calls.log")) || !readFileSync(join(l.fixtures, "calls.log"), "utf8").includes("run "));
  } finally {
    l.cleanup();
  }
});

for (const platform of ["mac-arm64", "linux-x64", "win-x64"])
  test(`--run fetches a branch dispatch's ${platform} engine, checks it and unpacks it`, () => {
    const l = lab();
    try {
      dispatchRun(l);
      devArtifact(l, platform);
      const out = join(l.dir, "engine");
      const r = l.fetch("--run", String(RUN), "--platform", platform, "--out", out);
      assert.equal(r.status, 0, r.stderr);
      assert.equal(r.stdout.trim(), out);
      if (platform === "win-x64") assert.equal(readFileSync(join(out, "chrome-win/chrome.exe"), "utf8"), "engine");
      else assert.match(readFileSync(join(out, "Chromium Framework.framework/Resources/Info.plist"), "utf8"), /^engine ArdiaCore-/);
      const record = JSON.parse(readFileSync(join(out, "ci-engine.json"), "utf8"));
      assert.equal(record.run, RUN);
      assert.equal(record.attempt, `${RUN}-2`);
      assert.equal(record.head, HEAD);
      assert.equal(record.platform, platform);
      assert.equal(record.claimed_key, KEY);
      assert.ok(record.files.some((f) => /\.(tar\.xz|zip)$/.test(f.name) && /^[0-9a-f]{64}$/.test(f.sha256)));
      assert.match(readFileSync(join(l.fixtures, "calls.log"), "utf8"), new RegExp(`run download ${RUN} -R ardia-browser/ardia -n engine-dev-${platform}`));
    } finally {
      l.cleanup();
    }
  });

test("--run's default folder is the cache's run-<id> entry, apart from pull request engines", () => {
  const l = lab();
  try {
    dispatchRun(l);
    devArtifact(l, "linux-x64");
    const r = l.fetch("--run", String(RUN), "--platform", "linux-x64");
    assert.equal(r.status, 0, r.stderr);
    assert.equal(r.stdout.trim(), join(l.dir, "cache", "ardia", "ci-engines", `run-${RUN}`, `linux-x64-${HEAD.slice(0, 12)}`));
  } finally {
    l.cleanup();
  }
});

test("--run refuses an artifact whose archive or a listed file doesn't match its SHA-256, and leaves nothing behind", () => {
  const l = lab();
  try {
    dispatchRun(l);
    devArtifact(l, "mac-arm64", { tamper: true });
    const out = join(l.dir, "engine");
    const r = l.fetch("--run", String(RUN), "--platform", "mac-arm64", "--out", out);
    assert.equal(r.status, 1);
    assert.match(r.stderr, /ArdiaCore-bbbbbbbbbbbb\.tar\.xz doesn't match its SHA-256/);
    assert.ok(!existsSync(out));
  } finally {
    l.cleanup();
  }
});

test("--run refuses an engine archive no checksum file covers", () => {
  const l = lab();
  try {
    dispatchRun(l);
    devArtifact(l, "win-x64", { checksum: false });
    const r = l.fetch("--run", String(RUN), "--platform", "win-x64", "--out", join(l.dir, "engine"));
    assert.equal(r.status, 1);
    assert.match(r.stderr, /no \.sha256 or SHA256SUMS in the artifact covers ardia-chromium-win-x64\.zip/);
  } finally {
    l.cleanup();
  }
});

test("--run refuses an artifact that isn't flat plain files with an engine key", () => {
  for (const [extra, message] of [
    [(f) => mkdirSync(join(f, "nested")), /isn't a regular file/],
    [(f) => rmSync(join(f, "engine-key")), /has no engine-key/],
    [(f) => writeFileSync(join(f, "engine-key"), "short\n"), /engine-key isn't a 40-character key/],
    [(f) => writeFileSync(join(f, "extra.sha256"), `${"0".repeat(64)}  missing.tar.xz\n`), /lists missing\.tar\.xz, which the artifact doesn't hold/],
    [(f) => writeFileSync(join(f, "Second.tar.xz"), "x"), /holds 2 engine archives/],
  ]) {
    const l = lab();
    try {
      dispatchRun(l);
      devArtifact(l, "linux-x64", { extra });
      const r = l.fetch("--run", String(RUN), "--platform", "linux-x64", "--out", join(l.dir, "engine"));
      assert.equal(r.status, 1, r.stderr);
      assert.match(r.stderr, message);
    } finally {
      l.cleanup();
    }
  }
});

test("--run names what's wrong with a run that has no engine-dev artifact to give", () => {
  const cases = [
    [{ workflowName: "Checks" }, /is a 'Checks' run, not Engine CI/],
    [{ event: "pull_request" }, /started by pull_request.*for a pull request use --pr/],
    [{}, /has no engine-dev-linux-x64 artifact.*3-day retention/],
    [null, /no run \d+ in ardia-browser\/ardia, or you can't see it/],
  ];
  for (const [run, message] of cases) {
    const l = lab();
    try {
      if (run) dispatchRun(l, run);
      const r = l.fetch("--run", String(RUN), "--platform", "linux-x64", "--out", join(l.dir, "engine"));
      assert.equal(r.status, 1, r.stderr);
      assert.match(r.stderr, message);
    } finally {
      l.cleanup();
    }
  }
});

test("--pr still takes the newest manifest from the engines repo and checks every file against it", () => {
  const l = lab();
  try {
    const release = join(l.fixtures, "release-pr-12");
    mkdirSync(release, { recursive: true });
    const archive = engineTar(l.dir, `ArdiaCore-${KEY.slice(0, 12)}-linux-x64.tar.xz`);
    const asset = `linux-x64-${HEAD.slice(0, 12)}-77-1-${KEY.slice(0, 12)}.tar.xz`;
    cpSync(archive, join(release, asset));
    const manifest = (attempt) => ({ format: 1, pr: 12, platform: "linux-x64", head: HEAD, attempt, claimed_key: KEY,
      files: [{ name: `ArdiaCore-${KEY.slice(0, 12)}-linux-x64.tar.xz`, asset, sha256: sha256(archive), size: readFileSync(archive).length }] });
    writeFileSync(join(release, "manifest-linux-x64-77-1.json"), JSON.stringify(manifest("77-1")));
    writeFileSync(join(release, "manifest-linux-x64-5-9.json"), JSON.stringify({ ...manifest("5-9"), files: [] }));
    writeFileSync(join(release, "assets.txt"), ["manifest-linux-x64-5-9.json", "manifest-linux-x64-77-1.json", asset].join("\n"));
    const r = l.fetch("--pr", "12", "--platform", "linux-x64", "--dest", join(l.dir, "engine"));
    assert.equal(r.status, 0, r.stderr);
    assert.equal(r.stdout.trim(), join(l.dir, "engine"));
    assert.ok(existsSync(join(l.dir, "engine", "Chromium Framework.framework/Resources/Info.plist")));
    assert.equal(JSON.parse(readFileSync(join(l.dir, "engine", "ci-engine.json"), "utf8")).attempt, "77-1");
    const fallback = l.fetch("--pr", "12", "--platform", "linux-x64");
    assert.equal(fallback.status, 0, fallback.stderr);
    assert.equal(fallback.stdout.trim(), join(l.dir, "cache", "ardia", "ci-engines", "pr-12", `linux-x64-${HEAD.slice(0, 12)}`));
    writeFileSync(join(release, asset), "tampered");
    const tampered = l.fetch("--pr", "12", "--platform", "linux-x64", "--dest", join(l.dir, "engine2"));
    assert.equal(tampered.status, 1);
    assert.match(tampered.stderr, /doesn't match its SHA-256/);
  } finally {
    l.cleanup();
  }
});

const MB = 1048576;
const ranged = join(here, "fetch_ranges.py");

async function storage(t, body, { ranges = true, fail = () => null, wait = () => null } = {}) {
  const seen = [];
  let open = 0;
  const lab = { seen, most: 0, links: 0 };
  const server = createServer(async (request, response) => {
    if (request.url.startsWith("/repos/")) {
      lab.links += 1;
      lab.api = { path: request.url, token: request.headers.authorization, accept: request.headers.accept };
      return response.writeHead(302, { Location: `${lab.api_url}/blob?link=${lab.links}` }).end();
    }
    const [, from, to] = /^bytes=(\d+)-(\d+)$/.exec(request.headers.range ?? "") ?? [];
    seen.push({ from: Number(from), to: Number(to), token: request.headers.authorization });
    const wrong = fail(seen.at(-1), lab, seen.length);
    await wait({ from: Number(from), to: Number(to) });
    if (wrong?.status) return response.writeHead(wrong.status).end();
    if (!ranges || from === undefined) return response.writeHead(200, { "Content-Length": body.length }).end(body);
    const part = body.subarray(Number(from), Number(to) + 1);
    response.writeHead(206, { "Content-Range": `bytes ${from}-${to}/${body.length}`, "Content-Length": part.length });
    if (wrong?.stopAfter !== undefined) return response.write(part.subarray(0, wrong.stopAfter), () => response.destroy());
    if (wrong?.hang) return response.write(part.subarray(0, 10));
    open += 1;
    lab.most = Math.max(lab.most, open);
    setTimeout(() => { open -= 1; response.end(part); }, part.length > 1 ? 60 : 0);
  });
  await new Promise((ready) => server.listen(0, "127.0.0.1", ready));
  t.after(() => { server.closeAllConnections(); server.close(); });
  lab.api_url = `http://127.0.0.1:${server.address().port}`;
  return lab;
}

function run(command, args, env) {
  const child = spawn(command, args, { env: { ...process.env, ...env }, detached: true });
  const said = { stdout: "", stderr: "" };
  for (const name of ["stdout", "stderr"]) child[name].on("data", (data) => { said[name] += data; });
  const done = new Promise((ready) => child.on("close", (status) => ready({ status, ...said })));
  return { child, done };
}

function folder(t) {
  const dir = mkdtempSync(join(tmpdir(), "fetch-ranges-test-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  return dir;
}

function stopAfter(t, started) {
  t.after(() => endGroup(started.child));
  return started;
}

const reachedBeforeExit = (waiting, done) => Promise.race([waiting, done.then(({ status, stderr }) => assert.fail(`exited ${status} before its ranges started: ${stderr}`))]);

function download(t, server, args = [], through = []) {
  const dir = folder(t);
  const started = run("python3", ["-I", "-B", ...through, ranged, "--path", "/repos/o/r/releases/assets/7", "--out", join(dir, "engine"), "--api", server.api_url, ...args], { GH_TOKEN: "secret-token", GITHUB_API_URL: "http://127.0.0.1:9" });
  return { dir, ...stopAfter(t, started) };
}

test("a file comes in parallel ranges, whole and in order, and the token never reaches storage", async (t) => {
  const body = randomBytes(41 * MB + 7);
  const server = await storage(t, body);
  const { dir, done } = download(t, server, ["--connections", "4", "--sha256", createHash("sha256").update(body).digest("hex")]);
  const { status, stderr } = await done;
  assert.equal(status, 0, stderr);
  assert.ok(readFileSync(join(dir, "engine")).equals(body));
  assert.deepEqual(readdirSync(dir), ["engine"]);
  assert.deepEqual(server.seen.slice(1).map(({ from }) => from / (8 * MB)).sort(), [0, 1, 2, 3, 4, 5]);
  assert.ok(server.most > 1 && server.most <= 4, `${server.most} at once`);
  assert.deepEqual(server.api, { path: "/repos/o/r/releases/assets/7", token: "Bearer secret-token", accept: "application/octet-stream" });
  assert.ok(server.seen.every(({ token }) => token === undefined));
  assert.match(stderr, /downloaded 41 MB in .* \(4 connections\)/);
});

test("storage that can't serve ranges is read as one stream", async (t) => {
  const body = randomBytes(9 * MB);
  const server = await storage(t, body, { ranges: false });
  const { dir, done } = download(t, server);
  const { status, stderr } = await done;
  assert.equal(status, 0, stderr);
  assert.ok(readFileSync(join(dir, "engine")).equals(body));
  assert.equal(server.seen.length, 2);
  assert.match(stderr, /\(1 connection\)/);
});

test("a range that breaks off goes on where it stopped, and an expired link is renewed", async (t) => {
  const body = randomBytes(20 * MB);
  const server = await storage(t, body, { fail: ({ from, to }, lab) => {
    if (from === 8 * MB && to > from && !lab.broke) { lab.broke = true; return { stopAfter: 5 * MB }; }
    if (from === 16 * MB && !lab.expired) { lab.expired = true; return { status: 403 }; }
    return null;
  } });
  const { dir, done } = download(t, server);
  const { status, stderr } = await done;
  assert.equal(status, 0, stderr);
  assert.ok(readFileSync(join(dir, "engine")).equals(body));
  assert.ok(server.seen.some(({ from, to }) => from > 8 * MB && from <= 13 * MB && to === 16 * MB - 1), JSON.stringify(server.seen));
  assert.equal(server.links, 2);
});

test("a wrong file, a refused range and an interrupt each leave nothing behind", { timeout: 60_000 }, async (t) => {
  const body = randomBytes(20 * MB);
  const wrong = download(t, await storage(t, body), ["--sha256", "0".repeat(64)]);
  assert.deepEqual(await wrong.done.then(({ status, stderr }) => [status, stderr]), [4, "engine doesn't match its SHA-256\n"]);
  assert.deepEqual(readdirSync(wrong.dir), []);
  const refused = download(t, await storage(t, body, { fail: ({ from }) => (from === 8 * MB ? { status: 404 } : null) }));
  assert.equal((await refused.done).status, 1);
  assert.deepEqual(readdirSync(refused.dir), []);
  for (const signal of ["SIGINT", "SIGTERM"]) {
    let reached;
    const waiting = new Promise((ready) => { reached = ready; });
    const stopped = download(t, await storage(t, body, { fail: ({ to }) => (to > 0 ? (reached(), { hang: true }) : null) }));
    await reachedBeforeExit(waiting, stopped.done);
    assert.match(readdirSync(stopped.dir).join(), /^\.engine\.\w+\.part$/);
    stopped.child.kill(signal);
    const { status, stderr } = await stopped.done;
    assert.equal(status, 130, `${signal}: ${stderr}`);
    assert.deepEqual(readdirSync(stopped.dir), [], signal);
  }
});

const RUN_SCRIPT = `
sys.argv = sys.argv[1:]
runpy.run_path(sys.argv[0], run_name="__main__")
`;
const MISSED_SIGNALS = {
  "doesn't wake the main thread": `import runpy, signal, sys, threading, time
threading.Thread(target=time.sleep, args=(3600,), daemon=True).start()
signal.pthread_sigmask(signal.SIG_BLOCK, {signal.SIGINT, signal.SIGTERM})${RUN_SCRIPT}`,
  "is raised where Python drops exceptions": `import runpy, signal, sys
install = signal.signal
def dropping(handler):
    def handle(*args):
        try:
            handler(*args)
        except KeyboardInterrupt:
            pass
    return handle
signal.signal = lambda number, handler: install(number, dropping(handler))${RUN_SCRIPT}`,
  "Python's thread pool turns into another error": `import runpy, signal, sys
install = signal.signal
def turning(handler):
    def handle(*args):
        try:
            handler(*args)
        except KeyboardInterrupt:
            raise RuntimeError("release unlocked lock")
    return handle
signal.signal = lambda number, handler: install(number, turning(handler))${RUN_SCRIPT}`,
};

for (const [how, wrapped] of Object.entries(MISSED_SIGNALS))
  test(`an interrupt that ${how} still stops the download`, { timeout: 60_000 }, async (t) => {
    const wrapper = join(folder(t), "wrapper.py");
    writeFileSync(wrapper, wrapped);
    for (const signal of ["SIGINT", "SIGTERM"]) {
      let reached;
      const waiting = new Promise((ready) => { reached = ready; });
      const stopped = download(t, await storage(t, randomBytes(20 * MB), { fail: ({ to }) => (to > 0 ? (reached(), { hang: true }) : null) }), [], [wrapper]);
      await reachedBeforeExit(waiting, stopped.done);
      stopped.child.kill(signal);
      const { status } = await Promise.race([stopped.done, new Promise((late) => setTimeout(late, 10_000, { status: "still running after 10 s" }).unref())]);
      assert.equal(status, 130, signal);
      assert.deepEqual(readdirSync(stopped.dir), [], signal);
    }
  });

const UNTIMED_WAIT = /\bas_completed\(|\bpool\.map\(|\bfor \w+ in [\w.]+\.std(?:out|err):|\.(?:result|wait|join|acquire|get)\(\s*\)|\bfutures\.wait\((?![^\n]*\btimeout=)/;

const CATCHES_INTERRUPT = /^[ \t]*except\b[^:]{0,400}\bKeyboardInterrupt\b/m;

const STORE_WAITS_ON_ITS_OWN_THREADS = ["tar_rc = tar_proc.wait()", "zstd_rc = zstd_proc.wait()", "rc = proc.wait()", "self.cond.wait()", "self.cond.wait()", "tar_rc = tar_proc.wait()", "zstd_rc = zstd_proc.wait()", "self.cond.wait()"];
const PACKAGING_WAITS_ON_POOL_THREADS = ["scripts/build/linux/package.py: xz.wait()", "scripts/build/linux/package.py: if xz.wait() != 0:"];
const STORE_URL_LOOKUPS = Array(3).fill("location, generation = url.get()");

function untimedWaitsThatMissInterrupts(source) {
  const handlers = [...source.matchAll(/\bsignal\.signal\(\s*[\w.]+,\s*(\w+)\s*\)/g)].map(([, name]) => name);
  return CATCHES_INTERRUPT.test(source) || handlers.some((name) => source.includes(`def ${name}(`)) ? source.split("\n").filter((line) => UNTIMED_WAIT.test(line)) : [];
}

test("no Python script that acts on a signal waits on its main thread without a timeout", () => {
  const handler = "def stop(*_):\n    raise KeyboardInterrupt\nsignal.signal(signal.SIGTERM, stop)\n";
  const caught = ["KeyboardInterrupt", "(OSError, KeyboardInterrupt) as error", "(\n    OSError,\n    KeyboardInterrupt,\n)"].map((errors) => `try:\n    work()\nexcept ${errors}:\n    pass\n`);
  for (const wait of ["for done in futures.as_completed(jobs):", "job.result()", "event.wait()", "thread.join()", "futures.wait(jobs)", "list(pool.map(work, jobs))", "for line in process.stdout:"]) {
    for (const stops of [handler, handler.replace("raise KeyboardInterrupt", "child.terminate()"), ...caught]) assert.deepEqual(untimedWaitsThatMissInterrupts(`${stops}${wait}\n`), [wait]);
    for (const other of ["raise KeyboardInterrupt\n", "with self.assertRaises(KeyboardInterrupt):\n", "try:\n    work()\nexcept OSError:\n    raise KeyboardInterrupt\n"]) assert.deepEqual(untimedWaitsThatMissInterrupts(`${other}${wait}\n`), []);
    assert.deepEqual(untimedWaitsThatMissInterrupts(`${wait}\n`), []);
  }
  assert.deepEqual(untimedWaitsThatMissInterrupts(`${handler}futures.wait(jobs, timeout=1)\njob.result(timeout=0)\n`), []);
  const root = join(here, "../..");
  const listed = spawnSync("git", ["ls-files", "-z", "--", ":!third_party"], { cwd: root, encoding: "utf8", maxBuffer: 64 * MB });
  assert.equal(listed.status, 0, listed.stderr);
  const files = listed.stdout.split("\0").filter((file) => {
    if (!statSync(join(root, file), { throwIfNoEntry: false })?.isFile()) return false;
    return file.endsWith(".py") || (/(^|\/)[^./]+$/.test(file) && /^#!.*python/.test(readFileSync(join(root, file), "utf8")));
  });
  for (const file of ["engine/scripts/fetch_ranges.py", "scripts/ci/test-runner.py", "scripts/build/linux/linux_formats.py", "scripts/build/linux/browser_slot.py", "engine/scripts/ci/artifact_store.py", "engine/scripts/ci/bin/timeout"]) assert.ok(files.includes(file), file);
  assert.deepEqual(files.flatMap((file) => untimedWaitsThatMissInterrupts(readFileSync(join(root, file), "utf8")).map((line) => `${file}: ${line.trim()}`)), [...STORE_URL_LOOKUPS, ...STORE_WAITS_ON_ITS_OWN_THREADS].map((line) => `engine/scripts/ci/artifact_store.py: ${line}`).concat(PACKAGING_WAITS_ON_POOL_THREADS));
});

function engineOnStorage(t) {
  const l = lab();
  t.after(l.cleanup);
  dispatchRun(l);
  const artifact = devArtifact(l, "linux-x64", { extra: (at) => writeFileSync(join(at, "padding.bin"), randomBytes(17 * MB)) });
  const zip = join(l.dir, "artifact.zip");
  const made = spawnSync("python3", ["-I", "-c", "import os, sys, zipfile\nwith zipfile.ZipFile(sys.argv[2], 'w') as z:\n    for n in os.listdir(sys.argv[1]): z.write(os.path.join(sys.argv[1], n), n)", artifact, zip], { encoding: "utf8" });
  assert.equal(made.status, 0, made.stderr);
  const body = readFileSync(zip);
  const list = (digest) => writeFileSync(join(l.fixtures, "artifact.txt"), `91 ${body.length} ${digest}\n`);
  list(sha256(zip));
  const out = join(l.dir, "output");
  const copy = join(l.dir, "engine/scripts");
  cpSync(join(here, "../../scripts/build/linux/interruptible.py"), join(l.dir, "scripts/build/linux/interruptible.py"));
  mkdirSync(join(copy, "ci"), { recursive: true });
  for (const file of ["fetch_ranges.py", "ci/artifact_store.py", "ci/snapshot_index.py", "ci/tree_scan.py"]) cpSync(join(here, file), join(copy, file));
  const start = (server, ...args) => {
    const shipped = readFileSync(script, "utf8");
    assert.equal(shipped.split('fetch_ranges.py" --path').length, 2);
    writeFileSync(join(copy, "fetch-ci-engine.sh"), shipped.replace('fetch_ranges.py" --path', `fetch_ranges.py" --api ${server.api_url} --path`));
    return stopAfter(t, run("bash", [join(copy, "fetch-ci-engine.sh"), ...args, "--platform", "linux-x64", "--out", out],
    { PATH: `${join(l.dir, "bin")}:${process.env.PATH}`, FAKE_GH_DIR: l.fixtures, XDG_CACHE_HOME: join(l.dir, "cache"), TMPDIR: join(l.dir, "tmp"), GITHUB_API_URL: "http://127.0.0.1:9" }));
  };
  const calls = () => readFileSync(join(l.fixtures, "calls.log"), "utf8");
  return { l, body, out, list, start, calls };
}

test("--run takes a large artifact in ranges, and falls back to gh when storage refuses", async (t) => {
  const { l, body, out, start, calls } = engineOnStorage(t);
  const server = await storage(t, body);
  const fetched = await start(server, "--run", String(RUN)).done;
  assert.equal(fetched.status, 0, fetched.stderr);
  assert.equal(fetched.stdout.trim(), out);
  assert.ok(existsSync(join(out, "Chromium Framework.framework/Resources/Info.plist")));
  assert.equal(server.api.path, "/repos/ardia-browser/ardia/actions/artifacts/91/zip");
  assert.ok(server.seen.length > 2);
  assert.doesNotMatch(calls(), /run download/);
  const refused = await start(await storage(t, body, { fail: () => ({ status: 404 }) }), "--run", String(RUN)).done;
  assert.equal(refused.status, 0, refused.stderr);
  assert.match(refused.stderr, /the parallel download failed \(exit 1, see above\); using one slower gh download/);
  assert.match(calls(), /run download/);
  assert.deepEqual(readdirSync(join(l.dir, "tmp")), []);
});

test("--run stops when the artifact isn't the one GitHub lists, without asking gh for it again", async (t) => {
  const { l, body, out, list, start, calls } = engineOnStorage(t);
  list("0".repeat(64));
  const { status, stderr } = await start(await storage(t, body), "--run", String(RUN)).done;
  assert.equal(status, 1);
  assert.match(stderr, /engine-dev-linux-x64 artifact doesn't match the SHA-256 GitHub lists for it/);
  assert.doesNotMatch(calls(), /run download/);
  assert.ok(!existsSync(out));
  assert.deepEqual(readdirSync(join(l.dir, "tmp")), []);
});

test("the token only ever goes to GitHub's API unless --api names another", () => {
  const source = readFileSync(ranged, "utf8");
  assert.match(source, /^API = "https:\/\/api\.github\.com"$/m);
  assert.match(source, /add_argument\("--api", default=API\)[^]*store\.API = options\.api/);
  assert.doesNotMatch(source, /os\.environ|getenv/);
  assert.doesNotMatch(readFileSync(script, "utf8"), /--api|GITHUB_API_URL/);
});

test("Ctrl-C stops --run instead of starting the slow download", { timeout: 60_000 }, async (t) => {
  const { l, body, start, calls } = engineOnStorage(t);
  let reached;
  const waiting = new Promise((ready) => { reached = ready; });
  const { child, done } = start(await storage(t, body, { fail: ({ to }) => (to > 0 ? (reached(), { hang: true }) : null) }), "--run", String(RUN));
  await reachedBeforeExit(waiting, done);
  process.kill(-child.pid, "SIGINT");
  assert.notEqual((await done).status, 0);
  assert.doesNotMatch(calls(), /run download/);
  assert.deepEqual(readdirSync(join(l.dir, "tmp")), []);
});

test("a second download to the same name that fails leaves the first one alone", { timeout: 60_000 }, async (t) => {
  const body = randomBytes(20 * MB);
  let reached;
  let finish;
  const halfway = new Promise((ready) => { reached = ready; });
  const held = new Promise((ready) => { finish = ready; });
  const slow = await storage(t, body, { wait: ({ from }) => (from === 16 * MB ? (reached(), held) : null) });
  const { dir, done } = download(t, slow);
  await reachedBeforeExit(halfway, done);
  const second = await run("python3", ["-I", "-B", ranged, "--path", "/repos/o/r/releases/assets/7", "--out", join(dir, "engine"), "--sha256", "0".repeat(64), "--api", (await storage(t, body)).api_url], { GH_TOKEN: "secret-token" }).done;
  assert.equal(second.status, 4);
  finish();
  const { status, stderr } = await done;
  assert.equal(status, 0, stderr);
  assert.ok(readFileSync(join(dir, "engine")).equals(body));
  assert.deepEqual(readdirSync(dir), ["engine"]);
});

test("--run falls back to gh when the artifact it got can't be unpacked", async (t) => {
  const { l, body, out, list, start, calls } = engineOnStorage(t);
  const broken = Buffer.from(body);
  broken.fill(0, body.length - 100);
  list(createHash("sha256").update(broken).digest("hex"));
  const { status, stderr } = await start(await storage(t, broken), "--run", String(RUN)).done;
  assert.equal(status, 0, stderr);
  assert.match(calls(), /run download/);
  assert.ok(existsSync(join(out, "Chromium Framework.framework/Resources/Info.plist")));
  assert.deepEqual(readdirSync(join(l.dir, "tmp")), []);
});

test("--pr takes a large release asset in ranges and still checks it against the manifest", async (t) => {
  const { l, start, calls } = engineOnStorage(t);
  const release = join(l.fixtures, "release-pr-12");
  mkdirSync(release, { recursive: true });
  const stage = join(l.dir, "big");
  mkdirSync(join(stage, "Chromium Framework.framework"), { recursive: true });
  writeFileSync(join(stage, "Chromium Framework.framework/engine"), randomBytes(17 * MB));
  const archive = join(release, "asset.tar.xz");
  assert.equal(spawnSync("tar", ["-cJf", archive, "-C", stage, "Chromium Framework.framework"]).status, 0);
  const body = readFileSync(archive);
  writeFileSync(join(release, "manifest-linux-x64-77-1.json"), JSON.stringify({ format: 1, pr: 12, platform: "linux-x64", head: HEAD, attempt: "77-1", claimed_key: KEY,
    files: [{ name: "ArdiaCore-linux-x64.tar.xz", asset: "asset.tar.xz", sha256: sha256(archive), size: body.length }] }));
  writeFileSync(join(release, "assets.txt"), "manifest-linux-x64-77-1.json https://api.github.com/repos/ardia-browser/engines/releases/assets/6\nasset.tar.xz https://api.github.com/repos/ardia-browser/engines/releases/assets/7\n");
  const server = await storage(t, body);
  const fetched = await start(server, "--pr", "12").done;
  assert.equal(fetched.status, 0, fetched.stderr);
  assert.equal(server.api.path, "/repos/ardia-browser/engines/releases/assets/7");
  assert.doesNotMatch(calls(), /-p asset\.tar\.xz/);
  const other = Buffer.from(body);
  other[body.length - 1] ^= 1;
  const tampered = await start(await storage(t, other), "--pr", "12").done;
  assert.equal(tampered.status, 1);
  assert.match(tampered.stderr, /ArdiaCore-linux-x64\.tar\.xz doesn't match its SHA-256/);
});
