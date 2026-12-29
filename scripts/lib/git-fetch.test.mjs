import assert from "node:assert/strict";
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { once } from "node:events";
import { existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import "./scratch-git.mjs";

const script = fileURLToPath(new URL("./git-fetch", import.meta.url));
const root = fileURLToPath(new URL("../../", import.meta.url));
const bash3 = existsSync("/bin/bash") ? "/bin/bash" : "bash";
const notWindows = { skip: process.platform === "win32" && "drives bash scripts" };

function scratch(t) {
  const dir = mkdtempSync(join(tmpdir(), "git-fetch-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  return dir;
}

function shallowClone(t) {
  const dir = scratch(t);
  const git = (where, ...args) => execFileSync("git", ["-C", join(dir, where), "-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false", ...args], { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] }).trim();
  execFileSync("git", ["init", "-q", "-b", "main", join(dir, "origin")]);
  for (const name of ["one", "two", "three"]) git("origin", "commit", "-q", "--allow-empty", "-m", name);
  execFileSync("git", ["clone", "-q", "--depth=1", `file://${join(dir, "origin")}`, join(dir, "clone")]);
  const known = () => git("clone", "rev-list", "--count", "HEAD");
  assert.equal(known(), "1");
  return { dir, git, known, clone: join(dir, "clone") };
}

const run = (args, options = {}) => spawnSync(bash3, [script, ...args], { encoding: "utf8", timeout: 60_000, ...options });

test("a fetch waits until the other git lets go of its lock, where plain git fails at once", notWindows, async (t) => {
  for (const [held, args] of [
    ["shallow.lock", ["--deepen=1", "origin", "main"]],
    ["refs/remotes/origin/main.lock", ["origin", "+main:refs/remotes/origin/main"]],
  ]) {
    const { git, known, clone } = shallowClone(t);
    git("origin", "commit", "-q", "--allow-empty", "-m", "four");
    const lock = join(clone, ".git", held);
    writeFileSync(lock, "");
    const plain = spawnSync("git", ["-C", clone, "fetch", ...args], { encoding: "utf8" });
    assert.notEqual(plain.status, 0, held);
    assert.match(plain.stderr, /\.lock': File exists/);
    const child = spawn(bash3, [script, "--wait", "30", "-C", clone, ...args], { stdio: ["ignore", "ignore", "pipe"] });
    let said = "";
    child.stderr.setEncoding("utf8").on("data", (chunk) => {
      said += chunk;
      if (said.includes("waiting for it")) rmSync(lock, { force: true });
    });
    const [code] = await once(child, "close");
    assert.equal(code, 0, said);
    assert.equal(said.match(/waiting for it/g)?.length, 1, said);
    assert.doesNotMatch(said, /fatal|error/, "the refused tries stay quiet");
    if (held === "shallow.lock") assert.ok(Number(known()) > 1, "the history is there");
    else assert.equal(git("clone", "rev-parse", "refs/remotes/origin/main"), git("origin", "rev-parse", "main"));
  }
});

test("a lock that a dead git left behind ends with git's error after the wait, and is never removed", notWindows, (t) => {
  const { clone, known } = shallowClone(t);
  const lock = join(clone, ".git/shallow.lock");
  writeFileSync(lock, "");
  const ran = run(["--wait", "1", "-C", clone, "--deepen=1", "origin", "main"]);
  assert.equal(ran.status, 128, ran.stderr);
  assert.match(ran.stderr, /shallow\.lock': File exists/);
  assert.match(ran.stderr, /gave up after waiting 1 s for the other git/);
  assert.ok(existsSync(lock));
  assert.equal(known(), "1");
});

test("only another git's work is waited for, and every other error ends it at once with git's own words and code", notWindows, (t) => {
  const fetched = (first, code) => {
    const dir = scratch(t);
    writeFileSync(join(dir, "git"), `#!/bin/bash\necho "$LC_ALL $*" >> "${dir}/calls"\n[ "$(wc -l < "${dir}/calls")" -gt 1 ] && exit 0\nprintf '%s\\n' "$FIRST" >&2\nexit ${code}\n`, { mode: 0o755 });
    const ran = run(["--wait", "20", "-C", "some where", "-q", "origin", "main"], { env: { ...process.env, PATH: `${dir}:${process.env.PATH}`, FIRST: first } });
    return { code: ran.status, said: ran.stderr, calls: readFileSync(join(dir, "calls"), "utf8").trim().split("\n") };
  };
  const call = "C -C some where fetch -q origin main";
  for (const busy of [
    "fatal: Unable to create '/a b/.git/shallow.lock': File exists.",
    "error: cannot lock ref 'refs/remotes/origin/main': Unable to create '/a/.git/refs/remotes/origin/main.lock': File exists.",
    "error: cannot lock ref 'refs/remotes/origin/main': is at cb3ae073a2fc but expected 5a7ffa59f593",
    "fatal: shallow file has changed since we read it",
  ]) {
    const waited = fetched(busy, 128);
    assert.deepEqual([waited.code, waited.calls], [0, [call, call]], busy);
  }
  for (const [other, code] of [
    ["fatal: couldn't find remote ref main", 128],
    ["fatal: unable to access 'https://x/': Could not resolve host: x", 128],
    ["fatal: Unable to create '/a/.git/shallow.lock': Permission denied", 128],
    ["error: cannot lock ref 'refs/remotes/origin/a/b': 'refs/remotes/origin/a' exists; cannot create 'refs/remotes/origin/a/b'", 1],
    ["", 124],
  ]) {
    const ended = fetched(other, code);
    assert.deepEqual([ended.code, ended.calls, ended.said.trim()], [code, [call], other]);
  }
});

test("a wrong wait is refused, and --help prints how to use it", notWindows, () => {
  for (const args of [["--wait", "soon"], ["--wait"], ["-C"]]) assert.equal(run(args).status, 64, args.join(" "));
  assert.match(run(["--help"]).stdout, /^Run git fetch, and wait[^]*never removes a lock/);
});

test("the film tools and the engine fetch wait for other gits too (#18303)", () => {
  const films = readdirSync(join(root, "scripts/dev/agent")).filter((name) => /^film-[a-z-]+$/.test(name)).map((name) => `scripts/dev/agent/${name}`);
  const paths = [...films, "scripts/dev/agent/merge-check.mjs", "scripts/build/linux/fetch-engine.sh"];
  const direct = paths.filter((path) => /"git",\s*\[?"fetch"|\bgit -C \S+ fetch\b|^\s*git fetch\b/m.test(readFileSync(join(root, path), "utf8").replace(/^#.*$/gm, "")));
  assert.deepEqual(direct, [], "fetch through scripts/lib/git-fetch: a film and an engine fetch run beside each other in one checkout");
  assert.ok(paths.filter((path) => readFileSync(join(root, path), "utf8").includes("lib/git-fetch")).length >= 6);
});
