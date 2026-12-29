import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { accessSync, chmodSync, constants, cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, symlinkSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { requirePackage } from "../../lib/packages.cjs";
import "../../lib/scratch-git.mjs";

const YAML = requirePackage("yaml");
const root = fileURLToPath(new URL("../../../", import.meta.url));
const script = join(root, "scripts/dev/agent/film-linux-app");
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
film.output = lambda *command: json.dumps({"event": "workflow_dispatch", "display_title": "agent-check sha nonce: command", "path": ${JSON.stringify(path)}} if command[-1].endswith("/runs/7") else {"artifacts": [artifact]})
print(json.dumps(film.find(film.name_of("${SHA}"))))`);
  };
  assert.equal(found(), `7/${nameOf(SHA)}`);
  assert.equal(found({ name: "NAME-x" }), null);
  assert.equal(found({ name: nameOf(OTHER) }), null);
  assert.equal(found({ expired: true }), null);
  assert.equal(found({ expires_at: "2020-01-01T00:00:00Z" }), null);
  assert.equal(found({}, { head_branch: "agent-check/x" }), null);
  assert.equal(found({}, { head_repository_id: 2 }), null);
  assert.equal(found({}, {}, ".github/workflows/agent-check.yml@refs/heads/main"), `7/${nameOf(SHA)}`);
  assert.equal(found({}, {}, ".github/workflows/ci.yml"), null);
  for (const said of ['"no json"', '"{}"', '(_ for _ in ()).throw(film.Problem("offline"))']) {
    assert.equal(answer(`film.output = lambda *command: ${said}\nprint(json.dumps(film.find(film.name_of("${SHA}", "after-"))))`), null, said);
  }
});

function lab(t) {
  const dir = scratch(t);
  const repo = join(dir, "repo");
  const git = (...args) => execFileSync("git", ["-C", repo, "-c", "user.name=t", "-c", "user.email=t@t", ...args], { encoding: "utf8" }).trim();
  mkdirSync(join(repo, "scripts/dev/agent"), { recursive: true });
  mkdirSync(join(repo, "scripts/build/linux"), { recursive: true });
  cpSync(script, join(repo, "scripts/dev/agent/film-linux-app"));
  cpSync(join(root, "scripts/dev/agent/deadline"), join(repo, "scripts/dev/agent/deadline"));
  cpSync(join(root, "scripts/lib/git-fetch"), join(repo, "scripts/lib/git-fetch"));
  for (const helper of ["package.py", "glibc_baseline.py", "interruptible.py", "linux_formats.py", "runtime_files.py"]) {
    cpSync(join(root, "scripts/build/linux", helper), join(repo, "scripts/build/linux", helper));
  }
  const builder = `#!/bin/bash
set -e
echo "$(cat source) $*" >> "${dir}/builds"
env | grep -E 'RUSTFLAGS|CARGO_PROFILE|CARGO_INCREMENTAL' | sort > "${dir}/env" || true
mkdir -p "${dir}/target"
printf '%s%s' "$(cat source)" "\${ARDIA_RELEASE_VERSION:+:$ARDIA_RELEASE_VERSION}" > "${dir}/target/built.so"
if [ -e "${dir}/read" ]; then mkdir -p "${dir}/target/x86_64-unknown-linux-gnu/ci-package"; echo "${dir}/target/built.so: $(cat "${dir}/read")" > "${dir}/target/x86_64-unknown-linux-gnu/ci-package/libardia_app_host.d"; fi
echo "${dir}/target/built.so"
`;
  writeFileSync(join(repo, "scripts/build/linux/build.sh"), builder, { mode: 0o755 });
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
  const file = join(repo, "scripts/dev/agent/film-linux-app");
  const run = (args, { system = UBUNTU, runner = "first", env = {}, setup = "" } = {}) => {
    const temp = join(dir, runner);
    mkdirSync(temp, { recursive: true });
    return python(`film.system = lambda: tuple(json.loads(${JSON.stringify(JSON.stringify(system))}))\n${setup}\nsys.argv = ["film-linux-app", *${JSON.stringify(args)}]\nsys.exit(film.main())`, {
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
  assert.match(failed.stderr, /build\.sh .* failed with exit code/);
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
  utimesSync(join(films.repo, "scripts/build/linux/build.sh"), old, old);
  keepFirst(films);
  const before = readFileSync(join(films.dir, "env"), "utf8");
  const after = films.run(["after", "--out", films.out], { env: { RUSTFLAGS: "-C x", CARGO_INCREMENTAL: "1", CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS: "-C y", CARGO_PROFILE_DEV_DEBUG: "0" } });
  assert.equal(after.status, 0, after.stderr);
  assert.equal(films.library(films.out), "head");
  assert.equal(before, "CARGO_INCREMENTAL=0\nCARGO_PROFILE_CI_PACKAGE_OPT_LEVEL=2\n");
  assert.equal(readFileSync(join(films.dir, "env"), "utf8"), before);
  const fresh = (path) => answer(`print(json.dumps(pathlib.Path(${JSON.stringify(join(films.repo, path))}).stat().st_mtime > 1600000000))`);
  assert.deepEqual([fresh("source"), fresh("scripts/build/linux/build.sh")], [true, false]);
  assert.match(after.stderr, /isn't kept, because it read files unknown/, "cargo has to say what it read");
});

test("only a kept engine that someone built by hand on a branch here is handed to the run", () => {
  const found = (run = {}, artifacts = [{ name: "engine-dev-linux-x64", expired: false }]) => {
    const said = { path: ".github/workflows/engine.yml", event: "workflow_dispatch", head_branch: "fix", head_repository: { full_name: "ardia-browser/ardia" }, ...run };
    const ran = python(`said, artifacts = json.loads(${JSON.stringify(JSON.stringify([said, artifacts]))})
film.output = lambda *command: ("${SHA}" if command[0] == "git" else json.dumps(said if command[-1].endswith("/runs/9") else {"artifacts": artifacts}))
film.find = lambda sha: "7/kept"
sys.argv = ["film-linux-app", "find", "--before", "main", "--engine", "9"]
sys.exit(film.main())`);
    if (ran.status === 0) return ran.stdout;
    assert.equal(ran.stdout, "--film-find-failed\n", "a refused engine stops scripts/dev/agent/run");
    return ran.stderr;
  };
  assert.equal(found(), "--download 7/kept --download 9/engine-dev-linux-x64\n");
  const byHand = /isn't an Engine CI run that someone started by hand on a branch/;
  for (const run of [{ event: "pull_request" }, { path: ".github/workflows/ci.yml" }, { head_branch: "main" }, { head_repository: { full_name: "someone/ardia" } }]) assert.match(found(run), byHand, JSON.stringify(run));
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

test("an engine is taken only where it is used", () => {
  const refuses = (tool, ...args) => spawnSync("python3", ["-I", "-B", join(root, "scripts/dev/agent", tool), ...args, "--engine", "9"], { encoding: "utf8", timeout: 60_000 }).stderr;
  assert.match(refuses("film-linux-app", "before", "--before", SHA, "--out", "x"), /unrecognized arguments: --engine/);
  assert.match(refuses("film-macos-app", "before", "--before", SHA, "--out", "x"), /unrecognized arguments: --engine/);
});

test("the engine's name and workflow are the ones Engine CI uses", () => {
  const path = answer("print(json.dumps(film.ENGINE_WORKFLOW))");
  const uploads = Object.values(YAML.parse(readFileSync(join(root, path), "utf8")).jobs).flatMap(({ steps = [] }) => steps).filter((one) => one.uses?.startsWith("actions/upload-artifact@"));
  const byHand = uploads.find((one) => one.with.name === "engine-dev-${{ matrix.platform }}");
  assert.equal(answer("print(json.dumps(film.APP.engine_artifact))"), "engine-dev-linux-x64");
  assert.match(byHand.if, /github\.event_name == 'workflow_dispatch'/);
  assert.equal(byHand.with["retention-days"], 3);
});

test("--help names the runner and system that before and after accept", () => {
  const [runner, [, cpu, , version]] = answer("print(json.dumps([film.APP.runner, film.APP.system]))");
  const shown = spawnSync("python3", ["-I", "-B", script, "--help"], { encoding: "utf8", timeout: 60_000 });
  assert.equal(shown.status, 0, shown.stderr);
  const help = shown.stdout.replace(/\s+/g, " ");
  assert.ok(help.includes(`Supported runner: --runner ${runner} (Ubuntu ${version}, ${cpu})`), help);
  assert.ok(help.includes(`only --runner ${runner} keeps its builds for later films`), help);
  const keeps = step("Find the builds to keep for later films").if;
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

const bash = (run, env) => spawnSync("bash", ["--norc", "-eo", "pipefail", "-c", run], { encoding: "utf8", env: { PATH: process.env.PATH, ...env } });

function uploads(temp) {
  const output = join(temp, "out");
  writeFileSync(output, "");
  const ran = bash(step("Find the builds to keep for later films").run, { RUNNER_TEMP: temp, GITHUB_OUTPUT: output });
  assert.equal(ran.status, 0, ran.stderr);
  return readFileSync(output, "utf8");
}

test("the workflow keeps only a before build this run made, and a missing one doesn't stop the run", (t) => {
  const dir = scratch(t);
  const names = (...folders) => {
    const temp = mkdtempSync(join(dir, "temp-"));
    for (const folder of folders) {
      mkdirSync(join(temp, "film-linux-app", folder), { recursive: true });
      writeFileSync(join(temp, "film-linux-app", folder, "manifest.json"), "{}");
    }
    return uploads(temp);
  };
  assert.equal(names(), "");
  assert.match(names(nameOf(SHA)), new RegExp(`^before-name=${nameOf(SHA)}\nbefore-path=/.*/film-linux-app/${nameOf(SHA)}\n$`));
  assert.equal(names("agent-check-x", `${nameOf(SHA)}-x`), "");
  const after = nameOf(SHA).replace("x64-", "x64-after-");
  assert.deepEqual(names(nameOf(SHA), after).split("\n").map((line) => line.split("=")[0]).filter(Boolean).toSorted(), ["after-name", "after-path", "before-name", "before-path"]);
  for (const side of ["before", "after"]) {
    const one = step(`Keep the ${side} build for later films`);
    assert.deepEqual([one.with.name, one.with.path, one["continue-on-error"]], [`\${{ steps.film.outputs.${side}-name }}`, `\${{ steps.film.outputs.${side}-path }}`, true]);
    assert.ok(one.if.includes(`steps.film.outputs.${side}-name != ''`) && job.steps.indexOf(step("Run")) < job.steps.indexOf(one));
  }
  const bin = join(dir, "bin");
  mkdirSync(bin);
  writeFileSync(join(bin, "gh"), "#!/bin/bash\nexit 1\n", { mode: 0o755 });
  const download = (wanted) => bash(step("Download artifacts of other runs").run, { PATH: `${bin}:${process.env.PATH}`, AGENT_DOWNLOAD_LIST: wanted, GITHUB_REPOSITORY: "o/r", RUNNER_TEMP: dir }).status;
  assert.equal(download(`7/${nameOf(SHA)}`), 0);
  assert.notEqual(download("7/unsigned-linux-x64"), 0);
});

test("a build that hangs is stopped with everything it started, says what was running and keeps nothing", (t) => {
  const films = lab(t);
  const pid = join(films.dir, "helper.pid");
  writeFileSync(join(films.repo, "scripts/build/linux/build.sh"), `#!/bin/bash\nsleep 600 & echo $! > "${pid}"\nwait\n`, { mode: 0o755 });
  const hung = python(`film.system = lambda: tuple(${JSON.stringify(UBUNTU)})\nfilm.LONGEST_STEP = 2\nsys.argv = ["film-linux-app", "after", "--out", ${JSON.stringify(films.out)}]\nsys.exit(film.main())`, {
    file: join(films.repo, "scripts/dev/agent/film-linux-app"),
    env: { GITHUB_ACTIONS: "true", RUNNER_TEMP: films.dir, AGENT_DOWNLOADS: join(films.dir, "downloads"), CARGO_TARGET_DIR: join(films.dir, "target") },
  });
  assert.equal(hung.status, 1, hung.stderr);
  assert.match(hung.stderr, /still running after 2 s[^]*sleep 600/);
  assert.match(hung.stderr, /film-linux-app: scripts\/build\/linux\/build\.sh app-lib --cpu was stopped after 2 seconds/);
  const state = spawnSync("ps", ["-o", "stat=", "-p", readFileSync(pid, "utf8").trim()], { encoding: "utf8" }).stdout.trim();
  assert.ok(!state || state.startsWith("Z"), `its helper still runs: ${state}`);
  assert.equal(existsSync(films.out), false);
});

function afterLab(t, read = (films) => join(films.repo, "source")) {
  const films = lab(t);
  const git = (...args) => execFileSync("git", ["-C", films.repo, "-c", "user.name=t", "-c", "user.email=t@t", ...args], { encoding: "utf8" }).trim();
  const write = (path, text) => {
    mkdirSync(join(films.repo, path, ".."), { recursive: true });
    writeFileSync(join(films.repo, path), text);
  };
  const file = join(films.repo, "scripts/dev/agent/film-linux-app");
  const commit = () => (git("add", "-A"), git("commit", "-q", "--allow-empty", "-m", "change"));
  const film = (runner) => films.run(["after", "--out", films.out], { runner });
  const name = () => answer('print(json.dumps(film.after_name("HEAD")))', { file });
  const planned = () => answer("print(json.dumps(film.after_name(film.working_tree())))", { file });
  const keptBy = (runner) => existsSync(join(films.dir, runner, "film-linux-app"));
  const download = (runner) => cpSync(join(films.dir, runner, "film-linux-app"), join(films.dir, "downloads/9"), { recursive: true });
  writeFileSync(join(films.dir, "read"), read(films));
  return { ...films, git, write, commit, film, afterName: name, planned, keptBy, download };
}

test("an after build is reused while only the film changes, and never once a source did", (t) => {
  const films = afterLab(t);
  const first = films.film("one");
  assert.match(first.stdout, /after: built and kept/, first.stderr);
  films.download("one");
  films.write("film/run.sh", "another take");
  films.write("scripts/dev/agent/my-film/run.sh", "another take");
  films.write(".agents/notes.md", "another note");
  films.commit();
  const again = films.film("two");
  assert.match(again.stdout, /after: reused/, again.stderr);
  assert.equal(films.library(films.out), "head");
  assert.equal(films.built().length, 1);
  assert.equal(films.keptBy("two"), false, "it isn't kept twice");
  films.write("source", "changed");
  films.commit();
  const changed = films.film("three");
  assert.match(changed.stdout, /after: built and kept/, changed.stderr);
  assert.equal(films.library(films.out), "changed");
});

test("every change to a file outside the film folders gives an after build another name, and undoing it gives the old one back", (t) => {
  const films = afterLab(t);
  films.write("crates/app/lib.rs", "one");
  films.write("crates/app/run.sh", "run");
  films.commit();
  const name = films.afterName();
  assert.match(name, /^film-linux-app-x64-after-[0-9a-f]{40}-[0-9a-f]{16}$/);
  const at = (path) => join(films.repo, path);
  const changes = {
    "an edit": () => films.write("crates/app/lib.rs", "two"),
    "a new file": () => films.write("crates/app/new.rs", ""),
    "a new folder at the top": () => films.write("tool/build.sh", ""),
    "a new file at the top": () => films.write("Cargo.toml", ""),
    "a name that only starts like a film folder": () => films.write("films/a.rs", ""),
    "a script outside scripts/dev/agent": () => films.write("scripts/build/linux/other.sh", ""),
    "a deleted file": () => rmSync(at("crates/app/lib.rs")),
    "a moved file": () => (cpSync(at("crates/app/lib.rs"), at("crates/app/moved.rs")), rmSync(at("crates/app/lib.rs"))),
    "a file made executable": () => chmodSync(at("crates/app/lib.rs"), 0o755),
    "a file that became a link": () => (rmSync(at("crates/app/run.sh")), symlinkSync("lib.rs", at("crates/app/run.sh"))),
  };
  const seen = new Set([name]);
  for (const [what, change] of Object.entries(changes)) {
    change();
    const planned = films.planned();
    films.commit();
    assert.equal(films.afterName(), planned, `${what}: find names what the runner will look for`);
    assert.ok(!seen.has(planned), what);
    seen.add(planned);
    films.git("revert", "--no-edit", "HEAD");
    assert.equal(films.afterName(), name, `${what}, undone`);
  }
});

test("find plans with uncommitted work and leaves the staged files alone", (t) => {
  const films = afterLab(t);
  films.write("source", "staged");
  films.git("add", "source");
  films.write("source", "edited after staging");
  films.write("new.rs", "untracked");
  const status = films.git("status", "--porcelain");
  const planned = films.planned();
  assert.equal(films.git("status", "--porcelain"), status);
  films.commit();
  assert.equal(films.afterName(), planned);
});

test("an after build isn't kept or reused when its name wouldn't tell what is in it", (t) => {
  const films = afterLab(t);
  films.film("clean");
  films.download("clean");
  films.write("source", "uncommitted");
  const edited = films.film("edited");
  assert.match(edited.stderr, /isn't kept, because the checkout has uncommitted changes, such as source/);
  assert.equal(films.library(films.out), "uncommitted");
  assert.equal(films.keptBy("edited"), false);
  for (const folder of ["film", "scripts/dev/agent", ".agents"]) {
    const reads = afterLab(t, ({ repo }) => `${repo}/source \\\n ${repo}/crates/../${folder}/my\\ words.txt`);
    const ran = reads.film("reads");
    assert.match(ran.stdout, /after: built \//, ran.stderr);
    assert.ok(ran.stderr.includes(`it read ${reads.repo}/${folder}/my words.txt, and changing that wouldn't build it again`), ran.stderr);
    assert.equal(reads.keptBy("reads"), false);
  }
});

test("the build scripts use nothing from the film folders on CI, because a change there doesn't build the app again", () => {
  const builders = ["scripts/build/macos.sh", "scripts/build/linux/build.sh", "scripts/build/linux/app_symbols.py", "scripts/lib/cargo-path.sh", "scripts/lib/runtime-shaders.sh", "scripts/lib/releases.sh", "engine/engine-key.sh", "scripts/release/premain-dylibs.mjs", "scripts/build/ubo/seed.mjs"];
  const uses = builders.flatMap((path) => readFileSync(join(root, path), "utf8").split("\n").filter((line) => !line.startsWith("  ") || line.includes("$repo") || line.includes("$root")).filter((line) => /(^|[\s"'/])(scripts\/dev\/agent|\.agents|film)\//.test(line)).map((line) => line.trim()));
  assert.deepEqual(uses, ['[[ -z "${CI:-}" && -x "$repo/scripts/dev/agent/locked" ]] && slot=("$repo/scripts/dev/agent/locked" cargo --wait 1500 --)']);
});

test("release films find and reuse only the matching version on both sides", (t) => {
  const films = afterLab(t);
  const version = "0.2.50-nightly.1";
  const run = (runner, release, expected) => {
    const flags = release ? ["--release-version", release] : [];
    for (const [side, args, source] of [["before", ["--before", films.base], "base"], ["after", [], "head"]]) {
      const result = films.run([side, ...args, ...flags, "--out", films.out], { runner, env: { ARDIA_RELEASE_VERSION: "9.9.9" } });
      assert.equal(result.status, 0, result.stderr);
      assert.ok(result.stdout.startsWith(`${side}: ${expected} `), result.stdout);
      assert.equal(films.library(films.out), release ? `${source}:${release}` : source);
    }
  };
  run("first", version, "built and kept");
  const names = Object.fromEntries(uploads(join(films.dir, "first")).trim().split("\n").map((line) => line.split("=")));
  films.download("first");
  films.write("film/run.sh", "another take");
  films.commit();
  const found = films.run(["find", "--before", films.base, "--after", "--release-version", version], {
    setup: 'film.find = lambda name: f"9/{name}"',
  });
  assert.equal(found.status, 0, found.stderr);
  assert.equal(found.stdout, `--download 9/${names["before-name"]} --download 9/${names["after-name"]}\n`);
  run("retry", version, "reused");
  assert.equal(films.built().length, 2);
  run("stable", "0.2.50", "built and kept");
  run("dev", null, "built and kept");
  films.write("source", "dirty");
  const dirty = films.run(["after", "--release-version", version, "--out", films.out], { runner: "dirty" });
  assert.equal(dirty.status, 0, dirty.stderr);
  assert.equal(films.library(films.out), `dirty:${version}`);
  assert.equal(films.keptBy("dirty"), false);
});

test("release films reject invalid versions before lookup or build and leave macOS unchanged", (t) => {
  const films = lab(t);
  for (const args of [["find"], ["find", "--after"], ["before", "--before", films.base, "--out", films.out], ["after", "--out", films.out]]) {
    const refused = films.run([...args, "--release-version", "v0.2.50"]);
    assert.equal(refused.status, 1, refused.stderr);
    assert.equal(refused.stdout, args[0] === "find" ? "--film-find-failed\n" : "");
    assert.match(refused.stderr, /bad version/);
  }
  assert.deepEqual(films.built(), []);
  const mac = spawnSync("python3", ["-I", "-B", join(root, "scripts/dev/agent/film-macos-app"), "find", "--release-version", "0.2.50"], { encoding: "utf8", timeout: 60_000 });
  assert.equal(mac.stdout, "--film-find-failed\n");
  assert.match(mac.stderr, /unrecognized arguments: --release-version/);
});

test("release films report import and syntax errors in the package validator without a traceback", (t) => {
  const films = lab(t);
  for (const broken of ["import missing_film_module", "def broken("]) {
    writeFileSync(join(films.repo, "scripts/build/linux/package.py"), broken);
    const result = films.run(["find", "--release-version", "0.2.50"]);
    assert.equal(result.status, 1, result.stderr);
    assert.equal(result.stdout, "--film-find-failed\n");
    assert.match(result.stderr, /couldn't load .*package\.py/);
    assert.doesNotMatch(result.stderr, /Traceback/);
  }
});

test("a busy film runner waits for the shared library or times out before building", (t) => {
  const films = afterLab(t);
  const setup = `import fcntl, os
from unittest.mock import Mock
holder = (pathlib.Path(os.environ["RUNNER_TEMP"]) / "film-linux-app.lock").open("a")
fcntl.flock(holder, fcntl.LOCK_EX | fcntl.LOCK_NB)
film.time = Mock()
film.time.monotonic.return_value = 0`;
  const args = ["after", "--out", films.out];
  const busy = films.run(args, { setup: `${setup}
film.time.sleep.side_effect = lambda seconds: setattr(film.time.monotonic, "return_value", film.LONGEST_STEP)` });
  assert.equal(busy.status, 1, busy.stderr);
  assert.match(busy.stderr, /timed out waiting for the film build/);
  assert.deepEqual(films.built(), []);
  const ready = films.run(args, { setup: `${setup}
film.time.sleep.side_effect = lambda seconds: holder.close()` });
  assert.equal(ready.status, 0, ready.stderr);
  assert.equal(films.built().length, 1);
});

test("release films hold the runner lock through the last copy of the shared library", (t) => {
  const films = afterLab(t);
  const setup = `import fcntl, os
def guarded(action):
    def check(*args):
        with (pathlib.Path(os.environ["RUNNER_TEMP"]) / "film-linux-app.lock").open("a") as lock:
            try:
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                return action(*args)
            raise AssertionError(f"{action} ran without the lock")
    return check
film.APP = film.APP._replace(build=guarded(film.APP.build), keep=guarded(film.APP.keep), place=guarded(film.APP.place))`;
  for (const args of [["before", "--before", films.base], ["after"]]) {
    for (const flags of [[], ["--release-version", "0.2.50"]]) {
      const result = films.run([...args, ...flags, "--out", films.out], { setup });
      assert.equal(result.status, 0, result.stderr);
      assert.match(result.stdout, /built and kept/);
    }
  }
});
