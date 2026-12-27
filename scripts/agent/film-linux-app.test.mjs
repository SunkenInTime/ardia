import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { accessSync, constants, cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { requirePackage } from "../lib/packages.cjs";
import "../lib/scratch-git.mjs";

const YAML = requirePackage("yaml");
const root = fileURLToPath(new URL("../../", import.meta.url));
const script = join(root, "scripts/agent/film-linux-app");
const job = YAML.parse(readFileSync(join(root, ".github/workflows/agent-check.yml"), "utf8")).jobs.run;
const step = (name) => job.steps.find((candidate) => candidate.name === name);
const SHA = "a".repeat(40);
const OTHER = "b".repeat(40);
const UBUNTU = ["Linux", "x86_64", "ubuntu", "24.04"];

function python(body, { file = script, env = {} } = {}) {
  const load = `import datetime, importlib.machinery, importlib.util, json, pathlib, sys\nloader = importlib.machinery.SourceFileLoader("film", ${JSON.stringify(file)})\nfilm = importlib.util.module_from_spec(importlib.util.spec_from_loader("film", loader))\nloader.exec_module(film)\n`;
  return spawnSync("python3", ["-I", "-B", "-c", load + body], { encoding: "utf8", timeout: 60_000, env: { ...process.env, ...env } });
}

function answer(body, options) {
  const ran = python(body, options);
  assert.equal(ran.status, 0, ran.stderr);
  return JSON.parse(ran.stdout.trim().split("\n").at(-1));
}

function scratch(t) {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), "film-linux-app-")));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  return dir;
}

const nameOf = (sha, file = script) => answer(`print(json.dumps(film.name_of("${sha}")))`, { file });

test("a kept build is named after its full commit and everything the build recipe says", (t) => {
  const name = nameOf(SHA);
  assert.match(name, new RegExp(`^film-linux-app-x64-${SHA}-[0-9a-f]{16}$`));
  assert.equal(nameOf(SHA), name);
  assert.notEqual(nameOf(OTHER), name);
  const recipe = readFileSync(script, "utf8");
  for (const [input, changed] of [['"ci-package"', '"release"'], ['OPT_LEVEL": "2"', 'OPT_LEVEL": "0"'], ['"--native", ', ""], ['"24.04"', '"26.04"'], ['"x86_64"', '"aarch64"']]) {
    assert.ok(recipe.includes(input), input);
    const file = join(scratch(t), "film-linux-app");
    writeFileSync(file, recipe.replace(input, changed));
    assert.notEqual(nameOf(SHA, file), name, `${input} is part of the name`);
  }
  for (const wrong of ["main", SHA.slice(1), `${SHA}/..`]) assert.notEqual(python(`film.name_of("${wrong}")`).status, 0, wrong);
});

test("only an unexpired build of main's workflow with the exact name is found, and a failed lookup finds nothing", () => {
  const found = (change = {}, run = {}, path = ".github/workflows/agent-check.yml") => {
    const artifact = { name: "NAME", expired: false, expires_at: "2099-01-01T00:00:00Z", ...change, workflow_run: { id: 7, head_branch: "main", head_repository_id: 1, repository_id: 1, ...run } };
    return answer(`artifact = json.loads(${JSON.stringify(JSON.stringify(artifact))})
artifact["name"] = artifact["name"].replace("NAME", film.name_of("${SHA}"))
film.output = lambda *command: json.dumps({"path": ${JSON.stringify(path)}} if command[-1].endswith("/runs/7") else {"artifacts": [artifact]})
print(json.dumps(film.find("${SHA}")))`);
  };
  assert.equal(found(), `7/${nameOf(SHA)}`);
  assert.equal(found({ name: "NAME-x" }), null);
  assert.equal(found({ name: nameOf(OTHER) }), null);
  assert.equal(found({ expired: true }), null);
  assert.equal(found({ expires_at: "2020-01-01T00:00:00Z" }), null);
  assert.equal(found({}, { head_branch: "agent-check/x" }), null);
  assert.equal(found({}, { head_repository_id: 2 }), null);
  assert.equal(found({}, {}, ".github/workflows/agent-check.yml@refs/heads/main"), `7/${nameOf(SHA)}`);
  assert.equal(found({}, {}, ".github/workflows/linux.yml"), null);
  for (const said of ['"no json"', '"{}"', '(_ for _ in ()).throw(film.Problem("offline"))']) {
    assert.equal(answer(`film.output = lambda *command: ${said}\nprint(json.dumps(film.find("${SHA}")))`), null, said);
  }
});

function lab(t) {
  const dir = scratch(t);
  const repo = join(dir, "repo");
  const git = (...args) => execFileSync("git", ["-C", repo, "-c", "user.name=t", "-c", "user.email=t@t", ...args], { encoding: "utf8" }).trim();
  mkdirSync(join(repo, "scripts/agent"), { recursive: true });
  mkdirSync(join(repo, "scripts/linux"));
  cpSync(script, join(repo, "scripts/agent/film-linux-app"));
  cpSync(join(root, "scripts/agent/deadline"), join(repo, "scripts/agent/deadline"));
  const builder = `#!/bin/bash\nset -e\necho "$(cat source) $*" >> "${dir}/builds"\nenv | grep -E 'RUSTFLAGS|CARGO_PROFILE|CARGO_INCREMENTAL' | sort > "${dir}/env" || true\nmkdir -p "${dir}/target"\ncat source > "${dir}/target/built.so"\necho "${dir}/target/built.so"\n`;
  writeFileSync(join(repo, "scripts/linux/build-gpui.sh"), builder, { mode: 0o755 });
  const commit = (source) => {
    writeFileSync(join(repo, "source"), source);
    git("add", ".");
    git("commit", "-q", "-m", source);
    return git("rev-parse", "HEAD");
  };
  mkdirSync(repo, { recursive: true });
  execFileSync("git", ["init", "-q", "-b", "main", repo]);
  const base = commit("base");
  const next = commit("next");
  const head = commit("head");
  git("remote", "add", "origin", repo);
  const file = join(repo, "scripts/agent/film-linux-app");
  const run = (args, { system = UBUNTU, runner = "first", env = {} } = {}) => {
    const temp = join(dir, runner);
    mkdirSync(temp, { recursive: true });
    return python(`film.system = lambda: tuple(json.loads(${JSON.stringify(JSON.stringify(system))}))\nsys.argv = ["film-linux-app", *${JSON.stringify(args)}]\nsys.exit(film.main())`, {
      file,
      env: { GITHUB_ACTIONS: "true", RUNNER_TEMP: temp, AGENT_DOWNLOADS: join(dir, "downloads"), CARGO_TARGET_DIR: join(dir, "target"), ...env },
    });
  };
  const built = () => (existsSync(join(dir, "builds")) ? readFileSync(join(dir, "builds"), "utf8").trim().split("\n") : []);
  const library = (out) => readFileSync(join(out, "libardia_app_host.so"), "utf8");
  return { dir, repo, base, next, head, run, built, library, out: join(dir, "out"), name: (sha) => nameOf(sha, file) };
}

function keepFirst(films) {
  const made = films.run(["before", "--before", films.base, "--out", films.out]);
  assert.equal(made.status, 0, made.stderr);
  const name = films.name(films.base);
  const downloaded = join(films.dir, "downloads/7", name);
  cpSync(join(films.dir, "first/film-linux-app", name), downloaded, { recursive: true });
  return downloaded;
}

test("a miss builds the base commit and keeps it, and a hit reuses it without a build", (t) => {
  const films = lab(t);
  keepFirst(films);
  assert.equal(films.library(films.out), "base");
  assert.equal(films.built().length, 1);
  assert.match(films.built()[0], /^base app-lib --cpu x64 --native --profile ci-package --target-dir /);
  rmSync(films.out, { recursive: true });
  const hit = films.run(["before", "--before", films.base, "--out", films.out], { runner: "second" });
  assert.equal(hit.status, 0, hit.stderr);
  assert.match(hit.stdout, /before: reused/);
  assert.equal(films.library(films.out), "base");
  assert.equal(films.built().length, 1);
  assert.equal(existsSync(join(films.dir, "second/film-linux-app")), false, "a reused build isn't kept again");
});

test("a build that failed keeps nothing and can be tried again on the same machine", (t) => {
  const films = lab(t);
  const before = ["before", "--before", films.base, "--out", films.out];
  writeFileSync(join(films.dir, "target"), "in the way");
  const failed = films.run(before);
  assert.equal(failed.status, 1, failed.stderr);
  assert.match(failed.stderr, /build-gpui\.sh .* failed with exit code/);
  assert.equal(existsSync(join(films.dir, "first/film-linux-app")), false);
  rmSync(join(films.dir, "target"));
  const again = films.run(before);
  assert.equal(again.status, 0, again.stderr);
  assert.equal(films.library(films.out), "base");
});

test("another base commit never gets a kept build", (t) => {
  const films = lab(t);
  keepFirst(films);
  const other = films.run(["before", "--before", films.next, "--out", films.out], { runner: "second" });
  assert.equal(other.status, 0, other.stderr);
  assert.equal(films.library(films.out), "next");
  assert.equal(films.built().length, 2);
});

test("a kept build that is cut short, altered or filed under another name is built again", (t) => {
  const films = lab(t);
  const downloaded = keepFirst(films);
  const manifest = readFileSync(join(downloaded, "manifest.json"), "utf8");
  const damage = [
    () => writeFileSync(join(downloaded, "libardia_app_host.so"), "bas"),
    () => rmSync(join(downloaded, "libardia_app_host.so")),
    () => writeFileSync(join(downloaded, "manifest.json"), "{"),
    () => writeFileSync(join(downloaded, "manifest.json"), manifest.replace(films.base, films.next)),
    () => rmSync(join(downloaded, "manifest.json")),
  ];
  damage.forEach((harm, index) => {
    writeFileSync(join(downloaded, "libardia_app_host.so"), "base");
    writeFileSync(join(downloaded, "manifest.json"), manifest);
    harm();
    const again = films.run(["before", "--before", films.base, "--out", films.out], { runner: `damaged-${index}` });
    assert.equal(again.status, 0, again.stderr);
    assert.match(again.stderr, /incomplete or altered/);
    assert.equal(films.library(films.out), "base");
    assert.equal(films.built().length, index + 2);
  });
});

test("both sides build with the same flags, and files the before build left older count as changed", (t) => {
  const films = lab(t);
  const old = new Date("2020-01-01");
  utimesSync(join(films.repo, "source"), old, old);
  utimesSync(join(films.repo, "scripts/linux/build-gpui.sh"), old, old);
  keepFirst(films);
  const before = readFileSync(join(films.dir, "env"), "utf8");
  const after = films.run(["after", "--out", films.out], { env: { RUSTFLAGS: "-C x", CARGO_INCREMENTAL: "1", CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS: "-C y", CARGO_PROFILE_DEV_DEBUG: "0" } });
  assert.equal(after.status, 0, after.stderr);
  assert.equal(films.library(films.out), "head");
  assert.equal(before, "CARGO_INCREMENTAL=0\nCARGO_PROFILE_CI_PACKAGE_OPT_LEVEL=2\n");
  assert.equal(readFileSync(join(films.dir, "env"), "utf8"), before);
  const fresh = (path) => answer(`print(json.dumps(pathlib.Path(${JSON.stringify(join(films.repo, path))}).stat().st_mtime > 1600000000))`);
  assert.deepEqual([fresh("source"), fresh("scripts/linux/build-gpui.sh")], [true, false]);
  assert.equal(existsSync(join(films.dir, "first/film-linux-app", films.name(films.head))), false, "after is never kept");
});

test("only a kept engine that someone built by hand on a branch here is handed to the run", () => {
  const found = (run = {}, artifacts = [{ name: "engine-dev-linux-x64", expired: false }]) => {
    const said = { path: ".github/workflows/engine-ci.yml", event: "workflow_dispatch", head_branch: "fix", head_repository: { full_name: "ardia-browser/ardia" }, ...run };
    const ran = python(`said, artifacts = json.loads(${JSON.stringify(JSON.stringify([said, artifacts]))})
film.output = lambda *command: ("${SHA}" if command[0] == "git" else json.dumps(said if command[-1].endswith("/runs/9") else {"artifacts": artifacts}))
film.find = lambda sha: "7/kept"
sys.argv = ["film-linux-app", "find", "--before", "main", "--engine", "9"]
sys.exit(film.main())`);
    assert.equal(ran.status === 0, ran.stdout !== "", "a refused engine prints nothing");
    return ran.stdout || ran.stderr;
  };
  assert.equal(found(), "--download 7/kept --download 9/engine-dev-linux-x64\n");
  const byHand = /isn't an Engine CI run that someone started by hand on a branch/;
  for (const run of [{ event: "pull_request" }, { path: ".github/workflows/linux.yml" }, { head_branch: "main" }, { head_repository: { full_name: "someone/ardia" } }]) assert.match(found(run), byHand, JSON.stringify(run));
  assert.match(found({ head_repository: null }), /couldn't read run 9/);
  for (const artifacts of [[], [{ name: "engine-dev-linux-x64", expired: true }], [{ name: "engine-dev-win-x64", expired: false }]]) assert.match(found({}, artifacts), /has no engine-dev-linux-x64/);
});

test("the after side gets the engine only when it is whole and built from this checkout's engine sources", (t) => {
  const films = lab(t);
  const folder = join(films.dir, "downloads/9/engine-dev-linux-x64");
  const archive = join(folder, "ArdiaCore-abc-linux-x64.tar.xz");
  const pack = (...browsers) => {
    const tree = mkdtempSync(join(films.dir, "tree-"));
    for (const browser of browsers) {
      mkdirSync(join(tree, browser), { recursive: true });
      writeFileSync(join(tree, browser, "chrome"), "browser", { mode: 0o755 });
      writeFileSync(join(tree, browser, "resources.pak"), "pak");
    }
    rmSync(folder, { recursive: true, force: true });
    mkdirSync(folder, { recursive: true });
    execFileSync("python3", ["-I", "-c", "import sys, tarfile\nwith tarfile.open(sys.argv[1], 'w:xz') as t: t.add(sys.argv[2], 'top')", archive, tree]);
    writeFileSync(`${archive}.sha256`, `${createHash("sha256").update(readFileSync(archive)).digest("hex")}  ArdiaCore-abc-linux-x64.tar.xz\n`);
    writeFileSync(join(folder, "ArdiaCore-abc-linux-x64-symbols.tar.xz"), "symbols");
    writeFileSync(join(folder, "engine-key"), "key-of-this-checkout\n");
  };
  mkdirSync(join(films.repo, "engine"));
  writeFileSync(join(films.repo, "engine/engine-key.sh"), '#!/bin/bash\n[ "$*" = "--platform linux HEAD" ] && echo key-of-this-checkout\n', { mode: 0o755 });
  const after = () => films.run(["after", "--engine", "9", "--out", films.out]);
  assert.match(after().stderr, /pass --download 9\/engine-dev-linux-x64/);
  pack("ardiacore-linux-x64");
  for (const again of [1, 2]) {
    const ran = after();
    assert.equal(ran.status, 0, ran.stderr);
    assert.match(ran.stdout, new RegExp(`engine key-of-this- of run 9, chrome SHA-256 ${createHash("sha256").update("browser").digest("hex")}`), `film ${again}`);
    assert.equal(readFileSync(join(films.out, "engine/resources.pak"), "utf8"), "pak");
    assert.doesNotThrow(() => accessSync(join(films.out, "engine/chrome"), constants.X_OK));
    assert.equal(existsSync(join(films.out, "engine-unpacked")), false);
    assert.equal(films.library(films.out), "head");
  }
  const builds = films.built().length;
  const refusals = [
    [() => writeFileSync(archive, "cut short"), /doesn't match its checksum/],
    [() => writeFileSync(`${archive}.sha256`, ""), /doesn't match its checksum/],
    [() => rmSync(`${archive}.sha256`), /No such file/],
    [() => writeFileSync(join(folder, "engine-key"), "key-of-another-commit\n"), /this checkout's engine sources make/],
    [() => cpSync(archive, join(folder, "ArdiaCore-two-linux-x64.tar.xz")), /brought 2 engine archives/],
    [() => pack("one", "two"), /holds 2 browsers/],
    [() => pack(), /holds 0 browsers/],
  ];
  for (const [harm, why] of refusals) {
    pack("ardiacore-linux-x64");
    harm();
    const refused = after();
    assert.equal(refused.status, 1, String(why));
    assert.match(refused.stderr, why);
  }
  assert.equal(films.built().length, builds, "a refused engine stops the film before anything compiles");
});

test("only the Linux tool takes an engine, and only where it is used", () => {
  const refuses = (tool, ...args) => spawnSync("python3", ["-I", "-B", join(root, "scripts/agent", tool), ...args, "--engine", "9"], { encoding: "utf8", timeout: 60_000 }).stderr;
  assert.match(refuses("film-linux-app", "before", "--before", SHA, "--out", "x"), /unrecognized arguments: --engine/);
  assert.match(refuses("film-macos-app", "after", "--out", "x"), /unrecognized arguments: --engine/);
});

test("the engine's name and workflow are the ones Engine CI uses", () => {
  const path = answer("print(json.dumps(film.ENGINE_WORKFLOW))");
  const uploads = Object.values(YAML.parse(readFileSync(join(root, path), "utf8")).jobs).flatMap(({ steps = [] }) => steps).filter((one) => one.uses?.startsWith("actions/upload-artifact@"));
  const byHand = uploads.find((one) => one.with.name === "engine-dev-${{ matrix.platform }}");
  assert.equal(answer("print(json.dumps(film.ENGINE))"), "engine-dev-linux-x64");
  assert.match(byHand.if, /github\.event_name == 'workflow_dispatch'/);
  assert.equal(byHand.with["retention-days"], 3);
});

test("--help names the runner and system that before and after accept", () => {
  const [runner, [, cpu, , version]] = answer("print(json.dumps([film.APP.runner, film.APP.system]))");
  const shown = spawnSync("python3", ["-I", "-B", script, "--help"], { encoding: "utf8", timeout: 60_000 });
  assert.equal(shown.status, 0, shown.stderr);
  const help = shown.stdout.replace(/\s+/g, " ");
  assert.ok(help.includes(`Supported runner: --runner ${runner} (Ubuntu ${version}, ${cpu})`), help);
  assert.ok(help.includes(`only --runner ${runner} keeps its before build for later films`), help);
  const keeps = step("Find the before build to keep for later films").if;
  assert.deepEqual([...keeps.matchAll(/inputs\.runner == '([^']+)'/g)].map(([, kept]) => kept).filter((kept) => kept.startsWith("ubuntu")), [runner]);
});

test("nothing compiles outside CI or on another system", (t) => {
  const films = lab(t);
  const before = ["before", "--before", films.base, "--out", films.out];
  assert.match(films.run(before, { env: { GITHUB_ACTIONS: "" } }).stderr, /only runs on the CI machine/);
  for (const system of [["Darwin", "arm64", null, null], ["Linux", "aarch64", "ubuntu", "24.04"], ["Linux", "x86_64", "ubuntu", "26.04"]]) {
    const refused = films.run(before, { system });
    assert.equal(refused.status, 1);
    assert.match(refused.stderr, /kept builds are for/);
  }
  assert.deepEqual(films.built(), []);
});

test("the workflow keeps only a before build this run made, and a missing one doesn't stop the run", (t) => {
  const bash = (run, env) => spawnSync("bash", ["--norc", "-eo", "pipefail", "-c", run], { encoding: "utf8", env: { PATH: process.env.PATH, ...env } });
  const dir = scratch(t);
  const names = (...folders) => {
    const temp = mkdtempSync(join(dir, "temp-"));
    for (const folder of folders) {
      mkdirSync(join(temp, "film-linux-app", folder), { recursive: true });
      writeFileSync(join(temp, "film-linux-app", folder, "manifest.json"), "{}");
    }
    writeFileSync(join(temp, "out"), "");
    const ran = bash(step("Find the before build to keep for later films").run, { RUNNER_TEMP: temp, GITHUB_OUTPUT: join(temp, "out") });
    assert.equal(ran.status, 0, ran.stderr);
    return readFileSync(join(temp, "out"), "utf8");
  };
  assert.equal(names(), "");
  assert.match(names(nameOf(SHA)), new RegExp(`^name=${nameOf(SHA)}\npath=/.*/film-linux-app/${nameOf(SHA)}\n$`));
  assert.equal(names("agent-check-x", `${nameOf(SHA)}-x`), "");
  const keep = step("Keep the before build for later films");
  assert.equal(keep.with.name, "${{ steps.film.outputs.name }}");
  assert.equal(keep.with.path, "${{ steps.film.outputs.path }}");
  assert.match(keep.if, /steps\.film\.outputs\.name != ''/);
  assert.equal(keep["continue-on-error"], true);
  assert.ok(job.steps.indexOf(step("Run")) < job.steps.indexOf(keep));
  const bin = join(dir, "bin");
  mkdirSync(bin);
  writeFileSync(join(bin, "gh"), "#!/bin/bash\nexit 1\n", { mode: 0o755 });
  const download = (wanted) => bash(step("Download artifacts of other runs").run, { PATH: `${bin}:${process.env.PATH}`, AGENT_DOWNLOAD_LIST: wanted, GITHUB_REPOSITORY: "o/r", RUNNER_TEMP: dir }).status;
  assert.equal(download(`7/${nameOf(SHA)}`), 0);
  assert.notEqual(download("7/linux-ci-bins-x64"), 0);
});

test("a build that hangs is stopped with everything it started, says what was running and keeps nothing", (t) => {
  const films = lab(t);
  const pid = join(films.dir, "helper.pid");
  writeFileSync(join(films.repo, "scripts/linux/build-gpui.sh"), `#!/bin/bash\nsleep 600 & echo $! > "${pid}"\nwait\n`, { mode: 0o755 });
  const hung = python(`film.system = lambda: tuple(${JSON.stringify(UBUNTU)})\nfilm.LONGEST_STEP = 2\nsys.argv = ["film-linux-app", "after", "--out", ${JSON.stringify(films.out)}]\nsys.exit(film.main())`, {
    file: join(films.repo, "scripts/agent/film-linux-app"),
    env: { GITHUB_ACTIONS: "true", RUNNER_TEMP: films.dir, AGENT_DOWNLOADS: join(films.dir, "downloads"), CARGO_TARGET_DIR: join(films.dir, "target") },
  });
  assert.equal(hung.status, 1, hung.stderr);
  assert.match(hung.stderr, /still running after 2 s[^]*sleep 600/);
  assert.match(hung.stderr, /film-linux-app: scripts\/linux\/build-gpui\.sh app-lib --cpu was stopped after 2 seconds/);
  const state = spawnSync("ps", ["-o", "stat=", "-p", readFileSync(pid, "utf8").trim()], { encoding: "utf8" }).stdout.trim();
  assert.ok(!state || state.startsWith("Z"), `its helper still runs: ${state}`);
  assert.equal(existsSync(films.out), false);
});
