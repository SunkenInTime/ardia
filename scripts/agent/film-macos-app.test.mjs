import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readlinkSync, realpathSync, rmSync, statSync, symlinkSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { requirePackage } from "../lib/packages.cjs";
import "../lib/scratch-git.mjs";

const YAML = requirePackage("yaml");
const root = fileURLToPath(new URL("../../", import.meta.url));
const script = join(root, "scripts/agent/film-macos-app");
const job = YAML.parse(readFileSync(join(root, ".github/workflows/agent-check.yml"), "utf8")).jobs.run;
const cacheEnv = YAML.parse(readFileSync(join(root, ".github/workflows/gpui.yml"), "utf8"), { merge: true }).jobs.macos.env;
const step = (name) => job.steps.find((candidate) => candidate.name === name);
const SHA = "a".repeat(40);
const OTHER = "b".repeat(40);
const [OWN, OLDER, SHARED, NEWEST] = ["1", "2", "3", "4"].map((digit) => digit.repeat(40));
const HEADER = "engine/ardiacore/src/ardia/core/public/ArdiaCore.h";
const MAC = ["Darwin", "arm64", "macos", "27"];

function python(body, { file = script, env = {} } = {}) {
  const load = `import importlib.machinery, importlib.util, json, sys\nloader = importlib.machinery.SourceFileLoader("macos", ${JSON.stringify(file)})\nmacos = importlib.util.module_from_spec(importlib.util.spec_from_loader("macos", loader))\nloader.exec_module(macos)\nfilm = macos.film\n`;
  return spawnSync("python3", ["-I", "-B", "-c", load + body], { encoding: "utf8", timeout: 60_000, env: { ...process.env, ...env } });
}

function answer(body, options) {
  const ran = python(body, options);
  assert.equal(ran.status, 0, ran.stderr);
  return JSON.parse(ran.stdout.trim().split("\n").at(-1));
}

const FILE = answer("print(json.dumps(film.APP.file))");

function scratch(t) {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), "film-macos-app-")));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  return dir;
}

const nameOf = (sha, file = script) => answer(`print(json.dumps(film.name_of("${sha}")))`, { file });

test("a kept app is named after its full commit and both scripts that hold the build recipe", (t) => {
  const name = nameOf(SHA);
  assert.match(name, new RegExp(`^film-macos-app-arm64-${SHA}-[0-9a-f]{16}$`));
  assert.notEqual(nameOf(OTHER), name);
  for (const changed of ["film-macos-app", "film-linux-app"]) {
    const dir = join(scratch(t), "scripts/agent");
    mkdirSync(dir, { recursive: true });
    for (const one of ["film-macos-app", "film-linux-app"]) cpSync(join(root, "scripts/agent", one), join(dir, one));
    assert.equal(nameOf(SHA, join(dir, "film-macos-app")), name);
    writeFileSync(join(dir, changed), `${readFileSync(join(dir, changed), "utf8")}\n`);
    assert.notEqual(nameOf(SHA, join(dir, "film-macos-app")), name, `${changed} is part of the name`);
  }
});

test("only an unexpired app from main's Agent check in this repository is found for the same base commit", () => {
  const found = (change = {}, run = {}, path = ".github/workflows/agent-check.yml") => {
    const artifact = { name: "NAME", expired: false, expires_at: "2099-01-01T00:00:00Z", ...change, workflow_run: { id: 7, head_branch: "main", head_repository_id: 1, repository_id: 1, ...run } };
    return answer(`artifact = json.loads(${JSON.stringify(JSON.stringify(artifact))})
artifact["name"] = artifact["name"].replace("NAME", film.name_of("${SHA}"))
film.output = lambda *command: json.dumps({"path": ${JSON.stringify(path)}} if command[-1].endswith("/runs/7") else {"artifacts": [artifact]})
print(json.dumps(film.find(film.name_of("${SHA}"))))`);
  };
  assert.equal(found(), `7/${nameOf(SHA)}`);
  assert.equal(found({ name: nameOf(OTHER) }), null, "another base commit");
  assert.equal(found({ expired: true }), null, "expired");
  assert.equal(found({ expires_at: "2020-01-01T00:00:00Z" }), null, "about to expire");
  assert.equal(found({}, { head_repository_id: 2 }), null, "a fork");
  assert.equal(found({}, { head_branch: "topic" }), null, "another branch");
  assert.equal(found({}, {}, ".github/workflows/gpui.yml"), null, "another workflow");
});

test("a GitHub lookup that hangs is stopped, and the film builds its own before app", (t) => {
  const bin = scratch(t);
  writeFileSync(join(bin, "gh"), "#!/bin/sh\nexec sleep 50\n", { mode: 0o755 });
  const began = Date.now();
  const ran = python(`film.SECONDS["gh"] = 1\nprint(json.dumps(film.find(film.name_of("${SHA}"))))`, { env: { PATH: `${bin}:${process.env.PATH}` } });
  assert.equal(ran.stdout.trim(), "null", ran.stderr);
  assert.match(ran.stderr, /film-macos-app: couldn't look for a kept build.*was stopped after 1 seconds/);
  assert.ok(Date.now() - began < 40_000);
});

function lab(t) {
  const dir = scratch(t);
  const repo = join(dir, "repo");
  const git = (...args) => execFileSync("git", ["-C", repo, "-c", "user.name=t", "-c", "user.email=t@t", ...args], { encoding: "utf8" }).trim();
  for (const folder of ["scripts/agent", ".agent-check-tools/scripts/ci", "target"]) mkdirSync(join(repo, folder), { recursive: true });
  for (const one of ["film-macos-app", "film-linux-app", "deadline"]) cpSync(join(root, "scripts/agent", one), join(repo, "scripts/agent", one));
  cpSync(join(root, "scripts/lib/git-fetch"), join(repo, "scripts/lib/git-fetch"));
  cpSync(join(root, "scripts/ci/gpui-cache-times.py"), join(repo, ".agent-check-tools/scripts/ci/gpui-cache-times.py"));
  const builder = `#!/bin/bash
set -e
echo "$(cat source) $*" >> "${dir}/builds"
if [ -n "\${ARDIACORE_FRAMEWORK:-}" ]; then cp "$ARDIACORE_FRAMEWORK/Chromium Framework" "${dir}/framework"; ARDIACORE_ENGINE_TABLE=/dev/null ARDIA_ENGINE_CACHE="${dir}"; else rm -f "${dir}/framework"; fi
cat "$ARDIACORE_ENGINE_TABLE" > "${dir}/engine"
[ -e "$ARDIA_ENGINE_CACHE/downloaded" ] || cp "$ARDIACORE_ENGINE_TABLE" "$ARDIA_ENGINE_CACHE/downloaded"
cat "$ARDIA_ENGINE_CACHE/downloaded" > "${dir}/bundled"
env | grep -vE "ENGINE_(TABLE|CACHE)|ARDIACORE_FRAMEWORK" | grep -E 'RUSTFLAGS|CARGO_(PROFILE|INCREMENTAL|TARGET_DIR)|^ARDIA' | sort > "${dir}/env" || true
[ ! -e "${dir}/broken" ]
while [ "$1" != --out ]; do shift; done
rm -rf "$2/Ardia.app"
mkdir -p "$2/Ardia.app/Contents/MacOS"
cat source > "$2/Ardia.app/Contents/MacOS/ardia"
chmod +x "$2/Ardia.app/Contents/MacOS/ardia"
ln -s MacOS "$2/Ardia.app/Contents/Current"
for part in Resources/ContentRules/rulesets.json Resources/HSTS/hosts.bin Resources/Extensions/ublock/manifest.json Frameworks/libardia_translate.dylib Frameworks/libardia_popovers.dylib; do
  mkdir -p "$2/Ardia.app/Contents/$(dirname "$part")"
  [ "$part" = "$(cat "${dir}/fails" 2>/dev/null)" ] || echo part > "$2/Ardia.app/Contents/$part"
done
if [ -e "${dir}/read" ]; then mkdir -p "$CARGO_TARGET_DIR/debug"; echo "$CARGO_TARGET_DIR/debug/ardia: $(cat "${dir}/read")" > "$CARGO_TARGET_DIR/debug/ardia.d"; fi
echo "==> ready: $2/Ardia.app"
`;
  writeFileSync(join(repo, "scripts/build-gpui-macos.sh"), builder, { mode: 0o755 });
  writeFileSync(join(repo, "steady"), "steady");
  mkdirSync(join(repo, dirname(HEADER)), { recursive: true });
  writeFileSync(join(repo, HEADER), "calls 1\n");
  mkdirSync(join(repo, "packages/ardiacore"), { recursive: true });
  writeFileSync(join(repo, "engine/engine-key.sh"), `#!/bin/bash\ncat "${dir}/key"\n`, { mode: 0o755 });
  writeFileSync(join(dir, "key"), OWN);
  const engines = [["# the engines"], [OWN, "engine-own", "sum-own"], [OLDER, "engine-older", "sum-older", SHARED], [NEWEST, "engine-newest", "sum-newest"]];
  writeFileSync(join(repo, "packages/ardiacore/prebuilt-engines.tsv"), engines.map((row) => `${row.join("\t")}\n`).join(""));
  execFileSync("git", ["init", "-q", "-b", "main", repo]);
  writeFileSync(join(repo, ".git/info/exclude"), "/target/\n/.agent-check-tools/\n");
  const commit = (source) => {
    writeFileSync(join(repo, "source"), source);
    git("add", ".");
    git("commit", "-q", "-m", source);
    return git("rev-parse", "HEAD");
  };
  const base = commit("base");
  git("tag", "engine-newest");
  writeFileSync(join(repo, "my-film.sh"), "film\n");
  const head = commit("head");
  git("remote", "add", "origin", repo);
  const file = join(repo, "scripts/agent/film-macos-app");
  const run = (args, { system = MAC, runner = "first", env = {}, lookup = "" } = {}) => {
    const temp = join(dir, runner);
    mkdirSync(temp, { recursive: true });
    return python(`${lookup}\nfilm.system = lambda: tuple(json.loads(${JSON.stringify(JSON.stringify(system))}))\nsys.argv = ["film-macos-app", *${JSON.stringify(args)}]\nsys.exit(film.main())`, {
      file,
      env: { GITHUB_ACTIONS: "true", RUNNER_TEMP: temp, AGENT_DOWNLOADS: join(dir, "downloads"), CARGO_TARGET_DIR: "target", ...env },
    });
  };
  const built = () => (existsSync(join(dir, "builds")) ? readFileSync(join(dir, "builds"), "utf8").trim().split("\n") : []);
  const out = join(dir, "out");
  const before = (options) => run(["before", "--before", base, "--out", out], options);
  const app = () => readFileSync(join(out, "Ardia.app/Contents/MacOS/ardia"), "utf8");
  return { dir, repo, git, base, head, run, before, built, out, app, name: nameOf(base, file) };
}

function keepFirst(films) {
  const made = films.before();
  assert.equal(made.status, 0, made.stderr);
  const downloaded = join(films.dir, "downloads/7", films.name);
  cpSync(join(films.dir, "first/film-macos-app", films.name), downloaded, { recursive: true });
  return downloaded;
}

test("a miss builds the base commit once, and a later run unpacks the same app without a build", (t) => {
  const films = lab(t);
  keepFirst(films);
  assert.equal(films.app(), "base");
  assert.equal(films.built().length, 1);
  assert.match(films.built()[0], /^base --brand dev --out /);
  rmSync(films.out, { recursive: true });
  const hit = films.before({ runner: "second" });
  assert.equal(hit.status, 0, hit.stderr);
  assert.match(hit.stdout, /before: reused .*Ardia\.app/);
  assert.equal(films.app(), "base");
  assert.ok(statSync(join(films.out, "Ardia.app/Contents/MacOS/ardia")).mode & 0o100, "the app can still start");
  assert.equal(readlinkSync(join(films.out, "Ardia.app/Contents/Current")), "MacOS", "the framework's links survive");
  assert.equal(films.built().length, 1);
  assert.equal(existsSync(join(films.dir, "second/film-macos-app")), false, "a reused app isn't kept again");
});

test("a before build puts the film's commit back, also when it fails, and refuses to lose changed files", (t) => {
  const films = lab(t);
  const intact = () => {
    assert.equal(films.git("rev-parse", "HEAD"), films.head);
    assert.equal(films.git("status", "--porcelain"), "");
    assert.equal(readFileSync(join(films.repo, "my-film.sh"), "utf8"), "film\n");
  };
  writeFileSync(join(films.dir, "broken"), "");
  const failed = films.before();
  assert.equal(failed.status, 1);
  assert.match(failed.stderr, /build-gpui-macos\.sh .* failed with exit code/);
  assert.equal(existsSync(join(films.dir, "first/film-macos-app")), false, "a failed build keeps nothing");
  intact();
  rmSync(join(films.dir, "broken"));
  assert.equal(films.before().status, 0);
  intact();
  writeFileSync(join(films.repo, "source"), "edited");
  const refused = films.before({ runner: "edited" });
  assert.equal(refused.status, 1);
  assert.match(refused.stderr, /it has changed files/);
  assert.equal(readFileSync(join(films.repo, "source"), "utf8"), "edited");
});

test("an app that is cut short, altered or filed under another name is built again", (t) => {
  const films = lab(t);
  const downloaded = keepFirst(films);
  const manifest = readFileSync(join(downloaded, "manifest.json"), "utf8");
  const archive = readFileSync(join(downloaded, FILE));
  const damage = [
    () => writeFileSync(join(downloaded, FILE), archive.subarray(1)),
    () => rmSync(join(downloaded, FILE)),
    () => writeFileSync(join(downloaded, "manifest.json"), manifest.replace(films.base, films.head)),
  ];
  damage.forEach((harm, index) => {
    writeFileSync(join(downloaded, FILE), archive);
    writeFileSync(join(downloaded, "manifest.json"), manifest);
    harm();
    const again = films.before({ runner: `damaged-${index}` });
    assert.equal(again.status, 0, again.stderr);
    assert.match(again.stderr, /film-macos-app: .* is incomplete or altered/);
    assert.equal(films.app(), "base");
    assert.equal(films.built().length, index + 2);
  });
});

test("both sides build with the GPUI cache's flags, and only files that match the cache keep its times", (t) => {
  const films = lab(t);
  const old = new Date("2020-01-01");
  const entry = (path) => films.git("ls-tree", films.base, path).split("\t")[0];
  const times = { steady: [entry("steady"), old.getTime() * 1e6], source: [`100644 blob ${OTHER}`, old.getTime() * 1e6] };
  writeFileSync(join(films.repo, "target/gpui-source-times.json"), JSON.stringify(times));
  utimesSync(join(films.repo, "source"), old, old);
  keepFirst(films);
  const sides = readFileSync(join(films.dir, "env"), "utf8");
  const cached = Object.entries({ ...cacheEnv, CARGO_TARGET_DIR: join(films.repo, "target") }).filter(([key]) => /^CARGO_(INCREMENTAL|PROFILE_DEV_|TARGET_)/.test(key));
  assert.equal(cached.length, 6);
  assert.deepEqual(sides.trim().split("\n").toSorted(), cached.map(([key, value]) => `${key}=${value}`).toSorted(), "the flags of the GPUI job that saves the cache");
  const after = films.run(["after", "--out", films.out], { env: { RUSTFLAGS: "-C x", CARGO_INCREMENTAL: "0", CARGO_PROFILE_DEV_DEBUG: "0", ARDIACORE_ENGINE_COMMIT: "x" } });
  assert.equal(after.status, 0, after.stderr);
  assert.equal(films.app(), "head", "after replaces the app that was there");
  assert.equal(readFileSync(join(films.dir, "env"), "utf8"), sides);
  const fresh = (path) => statSync(join(films.repo, path)).mtime > old;
  assert.deepEqual([fresh("source"), fresh("steady")], [true, false]);
});

test("an app gets its commit's own engine, or the newest one its commit lists, never one published later", (t) => {
  const films = lab(t);
  const engineFor = (key) => {
    writeFileSync(join(films.dir, "key"), key);
    const after = films.run(["after", "--out", films.out]);
    assert.equal(after.status, 0, after.stderr);
    return [readFileSync(join(films.dir, "engine"), "utf8"), /gets its newest, 444444444444; later engine changes aren't in the film/.test(after.stderr)];
  };
  assert.deepEqual(engineFor(OWN), [`${OWN}\tengine-own\tsum-own\t${OWN}\n`, false]);
  assert.deepEqual(engineFor(OLDER), [`${OLDER}\tengine-older\tsum-older\t${SHARED}\n`, false]);
  assert.deepEqual(engineFor(SHA), [`${SHA}\tengine-newest\tsum-newest\t${NEWEST}\n`, true]);
  const table = join(films.repo, "packages/ardiacore/prebuilt-engines.tsv");
  writeFileSync(table, `${readFileSync(table, "utf8")}${SHA}\tengine-listed\tsum-listed\n`);
  assert.deepEqual(engineFor(SHA), [`${SHA}\tengine-listed\tsum-listed\t${SHA}\n`, false]);
  assert.match(readFileSync(join(films.dir, "bundled"), "utf8"), /engine-listed/, "an engine listed since isn't taken from the older one's download");
});

test("the newest engine isn't used by an app whose engine calls have changed since", (t) => {
  const films = lab(t);
  writeFileSync(join(films.repo, HEADER), "calls 2\n");
  films.git("commit", "-qam", "another call");
  const after = () => films.run(["after", "--out", films.out]);
  assert.equal(after().status, 0, "its own engine still fits");
  const builds = films.built().length;
  writeFileSync(join(films.dir, "key"), SHA);
  writeFileSync(join(films.repo, "source"), "newer");
  films.git("commit", "-qam", "newer");
  const refused = after();
  assert.notEqual(refused.status, 0);
  assert.match(refused.stderr, /engine 444444444444 was built with another ArdiaCore\.h.*pass --engine/);
  assert.equal(films.built().length, builds, "nothing was built with it");
});

const NOTHING_KEPT = "film.find = lambda name: None";
const STOPS_RUN = "--film-find-failed\n";

function labWithAnotherHeader(t) {
  const films = lab(t);
  const fits = films.git("rev-parse", "HEAD");
  writeFileSync(join(films.repo, HEADER), "calls 2\n");
  films.git("commit", "-qam", "another call");
  writeFileSync(join(films.dir, "key"), SHA);
  return { ...films, fits, changed: films.git("rev-parse", "HEAD") };
}

test("find refuses an engine that doesn't fit before any run starts, and names the side and what to do", (t) => {
  const films = labWithAnotherHeader(t);
  const find = (args, lookup = NOTHING_KEPT) => films.run(["find", ...args], { lookup });
  const before = find(["--before", films.changed]);
  assert.equal(before.status, 1);
  assert.equal(before.stdout, STOPS_RUN);
  assert.match(before.stderr, /the before app can't be filmed: its \S+prebuilt-engines\.tsv doesn't list its own engine aaaaaaaaaaaa, and engine 444444444444 was built with another ArdiaCore\.h.*pass --before with a commit that lists its own engine/);
  const after = find(["--before", films.fits, "--after"]);
  assert.equal(after.status, 1);
  assert.equal(after.stdout, STOPS_RUN);
  assert.match(after.stderr, /the after app can't be filmed: .*pass --engine with an Engine CI run of this branch/);

  const fits = find(["--before", films.fits]);
  assert.deepEqual([fits.status, fits.stdout, fits.stderr], [0, "", ""]);
  const kept = find(["--before", films.changed, "--after"], 'film.find = lambda name: "7/kept"');
  assert.deepEqual([kept.status, kept.stdout], [0, "--download 7/kept --download 7/kept\n"], "a kept app needs no engine");
  const ownEngine = find(["--before", films.fits, "--after", "--engine", "9"], `${NOTHING_KEPT}\nfilm.find_engine = lambda run: "9/engine"`);
  assert.deepEqual([ownEngine.status, ownEngine.stdout], [0, "--download 9/engine\n"]);
  writeFileSync(join(films.dir, "key"), OWN);
  const listed = find(["--before", films.changed, "--after"]);
  assert.deepEqual([listed.status, listed.stderr], [0, ""], "a listed engine of its own needs no other look");
});

test("find reads an uncommitted header, asks the origin for the release without cutting the history, and leaves the rest to the run", (t) => {
  const films = lab(t);
  writeFileSync(join(films.dir, "key"), SHA);
  const find = () => films.run(["find", "--after"], { lookup: NOTHING_KEPT });
  assert.equal(find().status, 0);
  writeFileSync(join(films.repo, HEADER), "calls 3\n");
  assert.equal(find().stdout, STOPS_RUN);

  const origin = join(films.dir, "origin.git");
  execFileSync("git", ["clone", "-q", "--bare", films.repo, origin]);
  films.git("remote", "set-url", "origin", `file://${origin}`);
  films.git("commit", "-qam", "calls 3");
  films.git("tag", "-f", "engine-newest");
  const commits = films.git("rev-list", "--count", "HEAD");
  assert.equal(find().stdout, STOPS_RUN);
  assert.equal(films.git("rev-parse", "--is-shallow-repository"), "false");
  assert.equal(films.git("rev-list", "--count", "HEAD"), commits);

  rmSync(origin, { recursive: true });
  const offline = find();
  assert.deepEqual([offline.status, offline.stdout], [0, ""]);
  assert.match(offline.stderr, /couldn't check the engine of the after app here, so the run checks it/);
});

test("what find prints when it refuses stops scripts/agent/run before it sends anything", () => {
  const refused = answer("print(json.dumps(film.STOPS_RUN))");
  const ran = spawnSync(join(root, "scripts/agent/run"), ["--ci", "--runner", "macos", refused, "--", "true"], { encoding: "utf8", timeout: 60_000 });
  assert.equal(ran.status, 64, ran.stderr);
  assert.match(ran.stderr, /unknown option --film-find-failed/);
});

for (const tool of ["film-macos-app", "film-linux-app"]) {
  test(`${tool} find stops the run however it fails, and only find does`, () => {
    const call = (...args) => spawnSync("python3", ["-I", "-B", join(root, "scripts/agent", tool), ...args], { encoding: "utf8", timeout: 60_000 });
    for (const args of [["find", "--engine", "not-a-run"], ["find", "--befor"], ["find", "--before"], ["find", "--unknown"], ["fnid", "--before", "main"], []]) {
      const failed = call(...args);
      assert.equal(failed.status, 2, args.join(" "));
      assert.equal(failed.stdout, STOPS_RUN, args.join(" "));
      assert.match(failed.stderr, /usage: /);
    }
    const help = call("find", "--help");
    assert.equal(help.status, 0);
    assert.doesNotMatch(help.stdout, /^--film-find-failed$/m);
    for (const side of ["before", "after"]) assert.equal(call(side, "--unknown").stdout, "", side);
  });
}

test("a find that crashes stops the run too", () => {
  const crashed = python('film.find_sides = lambda options: 1 / 0\nsys.argv = ["film-macos-app", "find", "--before", "main"]\nsys.exit(film.main())');
  assert.equal(crashed.status, 1);
  assert.equal(crashed.stdout, STOPS_RUN);
  assert.match(crashed.stderr, /ZeroDivisionError/);
});

test("the newest engine is also checked when a numbered release holds it", (t) => {
  const films = lab(t);
  const table = join(films.repo, "packages/ardiacore/prebuilt-engines.tsv");
  writeFileSync(table, `${readFileSync(table, "utf8")}${OTHER}\t0.2.43-nightly.3\tsum-numbered\n`);
  films.git("commit", "-qam", "a numbered release");
  films.git("tag", "v0.2.43-nightly.3");
  writeFileSync(join(films.dir, "key"), SHA);
  const after = films.run(["after", "--out", films.out]);
  assert.equal(after.status, 0, after.stderr);
  assert.match(readFileSync(join(films.dir, "engine"), "utf8"), /\t0\.2\.43-nightly\.3\t/);
});

test("the after app bundles the engine of a run only when it is whole and built from this checkout's engine sources", (t) => {
  const films = lab(t);
  const folder = join(films.dir, "downloads/9/engine-dev-mac-arm64");
  const archive = join(folder, "ArdiaCore-abc.tar.xz");
  const pack = (...parents) => {
    const tree = mkdtempSync(join(films.dir, "tree-"));
    for (const parent of parents) {
      const framework = join(tree, parent, "Chromium Framework.framework");
      mkdirSync(join(framework, "Versions/1"), { recursive: true });
      writeFileSync(join(framework, "Versions/1/Chromium Framework"), "framework of run 9");
      symlinkSync("1", join(framework, "Versions/Current"));
      symlinkSync("Versions/Current/Chromium Framework", join(framework, "Chromium Framework"));
    }
    rmSync(folder, { recursive: true, force: true });
    mkdirSync(folder, { recursive: true });
    execFileSync("tar", ["-cJf", archive, "-C", tree, "."]);
    writeFileSync(`${archive}.sha256`, `${createHash("sha256").update(readFileSync(archive)).digest("hex")}  ArdiaCore-abc.tar.xz\n`);
    for (const beside of ["symbols", "source"]) writeFileSync(join(folder, `ArdiaCore-abc-${beside}.tar.xz`), beside);
    writeFileSync(join(folder, "engine-key"), `${OWN}\n`);
  };
  const after = (...engine) => films.run(["after", ...engine, "--out", films.out]);
  const bundled = () => existsSync(join(films.dir, "framework")) && readFileSync(join(films.dir, "framework"), "utf8");
  assert.match(after("--engine", "9").stderr, /pass --download 9\/engine-dev-mac-arm64/);
  pack("engine");
  for (const again of [1, 2]) {
    const ran = after("--engine", "9");
    assert.equal(ran.status, 0, ran.stderr);
    assert.match(ran.stdout, new RegExp(`checked engine ${OWN.slice(0, 12)} of run 9, framework SHA-256 ${createHash("sha256").update("framework of run 9").digest("hex")}`), `film ${again}`);
    assert.equal(bundled(), "framework of run 9");
    assert.equal(films.app(), "head");
  }
  writeFileSync(join(films.dir, "read"), join(films.repo, "source"));
  assert.match(after().stdout, /after: built and kept/);
  assert.match(after().stdout, /after: reused/);
  assert.equal(bundled(), false, "without --engine the app gets its commit's engine");
  const fresh = after("--engine", "9");
  assert.match(fresh.stderr, /isn't kept, because it holds the engine of run 9/);
  assert.doesNotMatch(fresh.stdout, /reused|kept/);
  assert.equal(bundled(), "framework of run 9", "a kept app with another engine isn't used");
  const builds = films.built().length;
  for (const [harm, why] of [
    [() => writeFileSync(archive, "cut short"), /doesn't match its checksum/],
    [() => writeFileSync(join(folder, "engine-key"), `${OLDER}\n`), /this checkout's engine sources make/],
    [() => cpSync(archive, join(folder, "ArdiaCore-two.tar.xz")), /brought 2 engine archives/],
    [() => rmSync(archive), /brought 0 engine archives/],
    [() => pack("one", "two"), /holds 2 frameworks/],
    [() => pack(), /holds 0 frameworks/],
  ]) {
    pack("engine");
    harm();
    const refused = after("--engine", "9");
    assert.equal(refused.status, 1, String(why));
    assert.match(refused.stderr, why);
  }
  assert.equal(films.built().length, builds, "a refused engine stops the film before anything compiles");
  assert.equal(answer("print(json.dumps(film.APP.engine_artifact))"), "engine-dev-mac-arm64");
});

test("--help names the runner and system that before and after accept", () => {
  const [runner, [, cpu, , version]] = answer("print(json.dumps([film.APP.runner, film.APP.system]))");
  const shown = spawnSync("python3", ["-I", "-B", script, "--help"], { encoding: "utf8", timeout: 60_000 });
  assert.equal(shown.status, 0, shown.stderr);
  const help = shown.stdout.replace(/\s+/g, " ");
  assert.ok(help.includes(`Supported runner: --runner ${runner} only (macOS ${version}, ${cpu})`), help);
  assert.ok(help.includes("before and after refuse every other system, including --runner macos-26 and --runner macos-15."), help);
});

test("nothing compiles outside CI or on another system", (t) => {
  const films = lab(t);
  assert.match(films.before({ env: { GITHUB_ACTIONS: "" } }).stderr, /only runs on the CI machine that scripts\/agent\/run --ci --runner macos starts/);
  for (const system of [["Darwin", "arm64", "macos", "26"], ["Darwin", "x86_64", "macos", "27"], ["Linux", "x86_64", "ubuntu", "24.04"]]) {
    assert.match(films.before({ system }).stderr, /kept builds are for/);
  }
  assert.deepEqual(films.built(), []);
});

test("Agent check keeps only an app this run built, for 3 days, never from a fork, and bounds its downloads", (t) => {
  const bash = (run, env) => spawnSync("bash", ["--norc", "-eo", "pipefail", "-c", run], { encoding: "utf8", env: { PATH: process.env.PATH, ...env } });
  const dir = scratch(t);
  const find = step("Find the builds to keep for later films");
  const outputs = (...folders) => {
    const temp = mkdtempSync(join(dir, "temp-"));
    for (const folder of folders) {
      mkdirSync(join(temp, "film-macos-app", folder), { recursive: true });
      writeFileSync(join(temp, "film-macos-app", folder, "manifest.json"), "{}");
    }
    writeFileSync(join(temp, "out"), "");
    const ran = bash(find.run, { RUNNER_TEMP: temp, GITHUB_OUTPUT: join(temp, "out") });
    assert.equal(ran.status, 0, ran.stderr);
    return readFileSync(join(temp, "out"), "utf8").replaceAll(temp, "TEMP");
  };
  const name = nameOf(SHA);
  assert.equal(outputs(), "", "a reused app leaves no folder, so nothing is uploaded");
  assert.equal(outputs(name), `before-name=${name}\nbefore-path=TEMP/film-macos-app/${name}\n`);
  assert.equal(outputs(`${name}-x`), "");
  assert.match(find.if, /inputs\.runner == 'macos'/);
  assert.match(find.if, /!github\.event\.repository\.fork/);
  const keep = step("Keep the before build for later films");
  assert.equal(keep.with["retention-days"], 3);
  assert.equal(keep.with.path, "${{ steps.film.outputs.before-path }}");
  assert.equal(keep["continue-on-error"], true);
  const after = name.replace("arm64-", "arm64-after-");
  assert.equal(outputs(after), `after-name=${after}\nafter-path=TEMP/film-macos-app/${after}\n`);
  assert.equal(step("Keep the after build for later films").with["retention-days"], 1);
  const bin = join(dir, "bin");
  mkdirSync(bin);
  writeFileSync(join(bin, "gh"), "#!/bin/bash\nexit 1\n", { mode: 0o755 });
  writeFileSync(join(bin, "timeout"), `#!/bin/bash\necho "$1 $2" >> "${dir}/limits"\nshift\nexec "$@"\n`, { mode: 0o755 });
  const download = (wanted) => bash(step("Download artifacts of other runs").run, { PATH: `${bin}:${dirname(process.execPath)}:/usr/bin:/bin`, AGENT_DOWNLOAD_LIST: wanted, GITHUB_REPOSITORY: "o/r", RUNNER_TEMP: dir }).status;
  assert.equal(download(`7/${name}`), 0, "a missing app doesn't stop the film");
  assert.notEqual(download("7/linux-ci-bins-x64"), 0);
  assert.equal(readFileSync(join(dir, "limits"), "utf8"), "600 gh\n600 gh\n");
});

test("an after app is unpacked instead of built again while only the film changes", (t) => {
  const films = lab(t);
  writeFileSync(join(films.dir, "read"), join(films.repo, "source"));
  const after = (runner) => films.run(["after", "--out", films.out], { runner });
  const first = after("one");
  assert.match(first.stdout, /after: built and kept/, first.stderr);
  cpSync(join(films.dir, "one/film-macos-app"), join(films.dir, "downloads/9"), { recursive: true });
  mkdirSync(join(films.repo, "film"));
  writeFileSync(join(films.repo, "film/run.sh"), "another take");
  films.git("add", ".");
  films.git("commit", "-q", "-m", "film");
  rmSync(films.out, { recursive: true });
  const again = after("two");
  assert.match(again.stdout, /after: reused/, again.stderr);
  assert.equal(films.app(), "head");
  assert.equal(films.built().length, 1);
});

test("an app that came out without a part the build can go on without is filmed but not kept, before and after", (t) => {
  const parts = answer("print(json.dumps(macos.BUILT_WITHOUT))");
  for (const [part, place] of Object.entries(parts)) {
    const films = lab(t);
    writeFileSync(join(films.dir, "read"), join(films.repo, "source"));
    writeFileSync(join(films.dir, "fails"), place.replace("*", "hosts.bin"));
    for (const side of [["before", "--before", films.base], ["after"]]) {
      const ran = films.run([...side, "--out", films.out]);
      assert.equal(ran.status, 0, ran.stderr);
      assert.match(ran.stdout, new RegExp(`${side[0]}: built /`), part);
      assert.ok(ran.stderr.includes(`this build isn't kept, because it came out without ${part}; a download may have failed`), ran.stderr);
      assert.equal(existsSync(join(films.dir, "first/film-macos-app")), false, `${side[0]} without ${part}`);
      assert.equal(films.app(), side[0] === "before" ? "base" : "head");
    }
    rmSync(join(films.dir, "fails"));
    assert.match(films.before().stdout, /before: built and kept/, `once ${part} is back`);
  }
});

test("the parts an app is checked for are the ones the build script goes on without", () => {
  const builder = readFileSync(join(root, "scripts/build-gpui-macos.sh"), "utf8");
  const said = [...builder.matchAll(/warning: [^\n]*(?:could not be (?:built|prepared|compiled))[^\n]*/g)].map(([line]) => line);
  assert.equal(said.length, 4, `a new part that may be left out needs a line in film-macos-app's BUILT_WITHOUT: ${said.join("\n")}`);
  for (const part of ["Resources/ContentRules/", "Resources/HSTS/", "Resources/Extensions", "libardia_translate.dylib libardia_popovers.dylib"]) assert.ok(builder.includes(part), part);
});

test("an app is packed with zstd where there is one, and a machine that can't read it builds again", (t) => {
  const dir = scratch(t);
  const [bare, zstd] = ["bare", "zstd"].map((name) => join(dir, name));
  for (const folder of [bare, zstd]) mkdirSync(folder);
  for (const tool of "awk bash cat chmod cp cut date dirname env git grep head kill ln mkdir mktemp mv node perl ps python3 readlink rm sed seq sh sleep sort tail tar touch tr uname wc".split(" ")) {
    symlinkSync(execFileSync("bash", ["-c", `type -P ${tool}`], { encoding: "utf8" }).trim(), join(bare, tool));
  }
  writeFileSync(join(zstd, "zstd"), `#!/bin/sh\ncase " $* " in *" -d "*) exec tail -c +5 ;; esac\nprintf '\\050\\265\\057\\375'\nexec cat\n`, { mode: 0o755 });
  const [without, having] = [{ PATH: bare }, { PATH: `${zstd}:${bare}` }];
  const file = (env) => answer("print(json.dumps(film.APP.file))", { env });
  assert.deepEqual([file(without), file(having)], ["Ardia.app.tar", "Ardia.app.tar.zst"]);
  const films = lab(t);
  const before = (runner, env) => {
    const ran = films.before({ runner, env });
    assert.equal(ran.status, 0, ran.stderr);
    assert.equal(films.app(), "base");
    return ran.stdout;
  };
  assert.match(before("first", having), /before: built and kept/);
  const folder = join(films.dir, "first/film-macos-app", films.name);
  assert.deepEqual([...readFileSync(join(folder, file(having))).subarray(0, 4)], [0x28, 0xb5, 0x2f, 0xfd], "zstd's own first bytes");
  cpSync(folder, join(films.dir, "downloads/9", films.name), { recursive: true });
  assert.match(before("without", without), /before: built and kept/);
  assert.match(before("having", having), /before: reused/);
});
