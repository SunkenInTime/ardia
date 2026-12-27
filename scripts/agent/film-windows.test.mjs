import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import "../lib/scratch-git.mjs";

const script = fileURLToPath(new URL("./film-windows", import.meta.url));
const driver = readFileSync(new URL("../windows/film-gpui.ps1", import.meta.url), "utf8");
const workflow = readFileSync(new URL("../../.github/workflows/film-windows.yml", import.meta.url), "utf8");
const engineCi = readFileSync(new URL("../../.github/workflows/engine-ci.yml", import.meta.url), "utf8");
const python = (body, ...args) => {
  const code = `
import importlib.machinery, importlib.util, json, pathlib, sys
sys.dont_write_bytecode = True
loader = importlib.machinery.SourceFileLoader("film", ${JSON.stringify(script)})
film = importlib.util.module_from_spec(importlib.util.spec_from_loader("film", loader))
loader.exec_module(film)
${body}`;
  return spawnSync("python3", ["-c", code, ...args], { encoding: "utf8" });
};
const scratch = (t) => {
  const root = mkdtempSync(join(tmpdir(), "film-windows-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  return root;
};
const TRUSTED = "trusted engine-dev-win-x64 extension.tar.gz";
const windows = process.platform === "win32";
const MANIFEST = JSON.stringify({ manifest_version: 3, name: "Probe", version: "1.0" });
const parse = (scenario) => {
  const code = `
import importlib.machinery, importlib.util, json, sys
sys.dont_write_bytecode = True
loader = importlib.machinery.SourceFileLoader("film", ${JSON.stringify(script)})
film = importlib.util.module_from_spec(importlib.util.spec_from_loader("film", loader))
loader.exec_module(film)
if sys.argv[1:] == ["verbs"]:
    print(json.dumps(sorted(film.VALUES)))
else:
    try:
        print(json.dumps(film.parse_scenario(sys.stdin.read())))
    except ValueError as problem:
        print(json.dumps(str(problem)))
`;
  const done = spawnSync("python3", ["-c", code, ...(scenario === undefined ? ["verbs"] : [])], { encoding: "utf8", input: scenario ?? "" });
  assert.equal(done.status, 0, done.stderr);
  return JSON.parse(done.stdout);
};

test("a scenario reads one step per line and keeps JSON and spaces whole", () => {
  assert.deepEqual(parse('setting mouseShortcuts {"a b": ["mouse:middle"]}\n\nkey ctrl+shift+l\nclick 95,400 middle\ntype two words\npress page:4,5\nrelease\nwheel window:130,360 down 3\n'), [
    ["setting", 'mouseShortcuts {"a b": ["mouse:middle"]}'],
    ["key", "ctrl+shift+l"],
    ["click", "95,400 middle"],
    ["type", "two words"],
    ["press", "page:4,5"],
    ["release", ""],
    ["wheel", "window:130,360 down 3"],
  ]);
});

test("a scenario that can't run is refused before a runner starts, with its line", () => {
  assert.match(parse("wait 1\njump 3"), /^line 2: no step called jump/);
  assert.match(parse("click here"), /^line 1: click can't take 'here'/);
  assert.match(parse("click 1,2 side"), /click can't take/);
  assert.match(parse("move tab:1,2"), /move can't take/);
  assert.match(parse("wheel 1,2 3"), /wheel can't take/);
  assert.match(parse("control run {command: x}"), /^line 1: control needs JSON/);
  assert.match(parse("shot ../out"), /shot can't take/);
  assert.match(parse("wait 100\nwait 100"), /keep it under 180 s/);
  assert.match(parse("setting theme 1"), /no steps to film/);
});

test("the Windows driver runs every step the script accepts, and no other", () => {
  const block = driver.slice(driver.indexOf("switch ($verb) {"), driver.indexOf("default { throw"));
  const handled = [...block.matchAll(/^\s+"([a-z]+)" \{/gm)].map(([, verb]) => verb).sort();
  assert.deepEqual(handled, parse());
});

test("each side runs the engine its own commit pins, read before the engine is fetched", () => {
  const pinned = workflow.indexOf("contents/scripts/windows/engine/prebuilt.json?ref=$($build.sha)");
  assert.ok(pinned > 0 && pinned < workflow.indexOf("fetch-engine.ps1 -Cpu"));
});

test("filming a branch runs main's workflow and driver, never the branch's own", (t) => {
  const root = scratch(t);
  const [origin, clone] = [join(root, "origin.git"), join(root, "clone")];
  const ran = (command, args, cwd) => spawnSync(command, args, { cwd, encoding: "utf8" });
  const git = (cwd, ...args) => {
    const done = ran("git", ["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null", ...args], cwd);
    assert.equal(done.status, 0, done.stderr);
    return done.stdout.trim();
  };
  const files = [".github/workflows/film-windows.yml", "scripts/windows/film-gpui.ps1"];
  const write = (text) => files.forEach((file) => writeFileSync(join(clone, file), text));
  const commit = (...asked) => ran("python3", ["-c", `
import importlib.machinery, importlib.util, os, sys
sys.dont_write_bytecode = True
os.environ.update({f"GIT_{who}_{what}": "t@example.com" for who in ("AUTHOR", "COMMITTER") for what in ("NAME", "EMAIL")})
loader = importlib.machinery.SourceFileLoader("film", "scripts/agent/film-windows")
film = importlib.util.module_from_spec(importlib.util.spec_from_loader("film", loader))
loader.exec_module(film)
print(film.scratch_commit("wait 1\\n", {"before": {}, "after": {"engine": {}} if "engine" in sys.argv else {}}, b"" if "engine" in sys.argv else b"\\x1f\\x8b\\r\\n\\x00\\xff"))
`, ...asked], clone);
  git(root, "init", "-q", "--bare", "-b", "main", origin);
  git(root, "init", "-q", "-b", "main", clone);
  for (const folder of [".github/workflows", "scripts/windows", "scripts/agent"]) mkdirSync(join(clone, folder), { recursive: true });
  copyFileSync(script, join(clone, "scripts/agent/film-windows"));
  git(clone, "remote", "add", "origin", origin);
  git(clone, "add", ".");
  git(clone, "commit", "-qm", "main without a recorder");
  git(clone, "push", "-q", "origin", "main");
  assert.match(commit().stderr, /main has no \.github\/workflows\/film-windows\.yml yet/);
  write("an older recorder");
  git(clone, "add", ".");
  git(clone, "commit", "-qm", "main with an older recorder");
  git(clone, "push", "-q", "origin", "main");
  assert.match(commit().stderr, /can't take another extension yet.*nothing was pushed/);
  assert.match(commit("engine").stderr, /can't take another engine yet.*nothing was pushed/);
  write(TRUSTED);
  git(clone, "add", ".");
  git(clone, "commit", "-qm", "main");
  git(clone, "push", "-q", "origin", "main");
  git(clone, "checkout", "-qb", "someone-elses-pr");
  write("untrusted");
  git(clone, "commit", "-qam", "pr");
  const made = commit();
  assert.equal(made.status, 0, made.stderr);
  const filmed = made.stdout.trim();
  for (const file of files) assert.equal(git(clone, "show", `${filmed}:${file}`), TRUSTED);
  assert.equal(git(clone, "show", `${filmed}:film-windows/scenario.txt`), "wait 1");
  assert.equal(spawnSync("git", ["show", `${filmed}:film-windows/extension.tar.gz`], { cwd: clone }).stdout.toString("hex"), "1f8b0d0a00ff", "the extension arrives byte for byte");
  assert.equal(git(clone, "rev-parse", `${filmed}^`), git(clone, "rev-parse", "main"));
});

test("help names every step", () => {
  const help = spawnSync("python3", [script, "--help"], { encoding: "utf8" }).stdout;
  for (const verb of parse()) assert.match(help, new RegExp(`\\b${verb}\\b`), verb);
});

const engineOf = (run, artifacts) => python(`
answers = json.loads(sys.argv[1])
film.api = lambda path: answers["artifacts" if "/artifacts" in path else "run"]
print(json.dumps(film.engine_of(7)))
`, JSON.stringify({ run: { id: 7, head_sha: "abc", path: ".github/workflows/engine-ci.yml", event: "workflow_dispatch", head_repository: { full_name: "ardia-browser/ardia" }, ...run }, artifacts: { artifacts } }));

test("an engine comes only from an Engine CI run started by hand here that still has one", () => {
  assert.deepEqual(JSON.parse(engineOf({}, [{ expired: false }]).stdout), { run: 7, sha: "abc" });
  for (const run of [{ path: ".github/workflows/windows.yml" }, { event: "pull_request" }, { head_repository: { full_name: "someone/ardia" } }]) {
    const refused = engineOf(run, [{ expired: false }]);
    assert.equal(refused.status, 1);
    assert.match(refused.stderr, /isn't an Engine CI run someone started by hand/);
  }
  for (const gone of [[], [{ expired: true }]]) assert.match(engineOf({}, gone).stderr, /run 7 has no engine-dev-win-x64/);
});

test("the engine's name is the one Engine CI uploads and the film workflow downloads", () => {
  const name = JSON.parse(python("print(json.dumps(film.ENGINE))").stdout);
  assert.match(engineCi, /name: engine-dev-\$\{\{ matrix\.platform \}\}/);
  assert.equal(name, "engine-dev-win-x64");
  assert.ok(workflow.includes(`gh run download $build.engine.run --name ${name} `));
});

test("an unpacked extension is packed whole, without its hidden files", { skip: windows && "refused on Windows" }, (t) => {
  const root = scratch(t);
  mkdirSync(join(root, "js"));
  mkdirSync(join(root, ".git"));
  for (const [name, text] of [["manifest.json", MANIFEST], ["js/a b.js", "1\r\n"], [".env", "secret"], [".git/config", "secret"]]) writeFileSync(join(root, name), text);
  const packed = python(`
import io, tarfile
archive = tarfile.open(fileobj=io.BytesIO(film.pack_extension(pathlib.Path(sys.argv[1]))[0]))
print(json.dumps({entry.name: archive.extractfile(entry).read().decode() for entry in archive}))
`, root);
  assert.equal(packed.status, 0, packed.stderr);
  assert.deepEqual(JSON.parse(packed.stdout), { "js/a b.js": "1\r\n", "manifest.json": MANIFEST });
});

const refusalIn = (t) => (make, before = "") => {
  const root = scratch(t);
  make(root);
  const done = python(`
film.LARGEST_EXTENSION = 200
${before}
try:
    film.pack_extension(pathlib.Path(sys.argv[1]))
except ValueError as problem:
    print(problem)
`, root);
  assert.equal(done.status, 0, done.stderr);
  return done.stdout;
};
const withFile = (name, text) => (root) => {
  writeFileSync(join(root, "manifest.json"), MANIFEST);
  writeFileSync(join(root, name), text);
};
const withLink = (root) => {
  withFile("a.js", "")(root);
  symlinkSync(tmpdir(), join(root, "linked"), "junction");
};

test("a folder that can't be a public test extension is refused before anything is pushed", { skip: windows && "refused on Windows" }, (t) => {
  const refusal = refusalIn(t);
  assert.match(refusal(() => {}), /no readable manifest\.json/);
  assert.match(refusal((root) => writeFileSync(join(root, "manifest.json"), '{"name": "Probe"}')), /needs manifest_version, name and version/);
  for (const name of ["Key.PEM", "id_rsa", "store.p12", "notes.env", "build.zip", "extension-license"]) assert.ok(refusal(withFile(name, "x")).startsWith(`${name} isn't a file type an extension needs`), name);
  for (const name of ["secrets.json", "client_secret.json", "my-credentials.js", "Service-Account.json", "passwords.txt", "api_key.txt"]) assert.ok(refusal(withFile(name, "x")).startsWith(`${name} looks like it holds a secret`), name);
  const keys = [["-----BEGIN RSA ", "PRIVATE KEY-----"], ['{"private', '_key": "x"}'], ["AKIA", "A".repeat(16)], ["ghp", `_${"a".repeat(36)}`], ["github", `_pat_${"a".repeat(20)}`], ["sk", `_live_${"a".repeat(16)}`], ["xoxb", `-${"1".repeat(10)}`], ["AIza", "a".repeat(35)]];
  for (const key of keys) assert.match(refusal(withFile("config.js", `const x = '${key.join("")}'`)), /config\.js looks like it holds a secret/, key[0]);
  assert.equal(refusal(withFile("tokenizer.js", "const key = 'k'")), "", "plain code passes");
  assert.match(refusal(withFile("big.js", "x".repeat(200))), /larger than/);
  assert.match(refusal(withLink), /linked is a link/);
  assert.match(refusal((root) => {
    withFile("a.js", "")(root);
    symlinkSync(join(root, "a.js"), join(root, "b.js"));
  }), /b\.js is a link/);
  for (const pipe of ["manifest.json", "a.js"]) {
    assert.match(refusal((root) => assert.equal(spawnSync("mkfifo", [join(root, pipe)]).status, 0)), new RegExp(`${pipe} is a special file`));
  }
});

test("a file swapped for a link after the folder was listed is never followed", { skip: windows && "refused on Windows" }, (t) => {
  const swap = `
opened = film.os.open
def swapped(name, flags, *rest, **where):
    if name == "a.js":
        film.os.unlink(name, dir_fd=where["dir_fd"])
        film.os.symlink("/etc/hosts", name, dir_fd=where["dir_fd"])
    return opened(name, flags, *rest, **where)
film.os.open = swapped`;
  assert.match(refusalIn(t)(withFile("a.js", ""), swap), /a\.js is a link/);
});

test("a system that can't read a folder without following its junctions refuses every extension", (t) => {
  assert.match(refusalIn(t)(withLink, windows ? "" : "del film.os.fwalk"), /needs macOS or Linux/);
});

test("names that Windows can't hold side by side are refused", () => {
  const problem = (...names) => python(`
try:
    film.check_windows_names(sys.argv[1:])
except ValueError as problem:
    print(problem)
`, ...names).stdout.trim();
  assert.equal(problem("a.js", "js/a.js", "js/b.js", "console.js", "com.js", "nul1.js"), "");
  assert.equal(problem("A.js", "a.js"), "a.js and A.js are the same name on Windows");
  assert.equal(problem("JS/a.js", "js/b.js"), "js and JS are the same name on Windows");
  for (const name of ["aux.js", "js/NUL.txt", "com1.min.js", "lpt9/a.js", "con .js", "dir./a.js", "dir /a.js", "a:b.js", "a?.js"]) assert.equal(problem(name), `${name} can't be a file name on Windows`);
});

test("only the step that downloads gets the token, and it takes an engine only from its own run and commit", () => {
  assert.equal(workflow.split("GH_TOKEN").length, 2);
  const [download, film] = [workflow.indexOf("- name: Ardia and its engine"), workflow.indexOf("- name: Film\n")];
  assert.ok(download < workflow.indexOf("GH_TOKEN") && workflow.indexOf("GH_TOKEN") < film);
  const fetched = workflow.indexOf("gh run download $build.engine.run");
  for (const rule of ['$run.path -ne ".github/workflows/engine-ci.yml"', '$run.event -ne "workflow_dispatch"', "$run.head_repository.full_name -ne $env:GH_REPO", "$run.head_sha -ne $build.engine.sha"]) {
    assert.ok(workflow.includes(rule) && workflow.indexOf(rule) < fetched, rule);
  }
});

test("the files that become public are named before anything is pushed", () => {
  const source = readFileSync(script, "utf8");
  const listed = source.indexOf('print(f"on a public branch: ');
  assert.ok(listed > 0 && listed < source.indexOf("    if asked.dry_run:\n        return") && listed < source.indexOf('out("git", "push", "origin"'));
});

test("the film starts only after the running Ardia showed the engine and the extension it was given", () => {
  const order = ["if ($EngineHash) { Confirm-Engine }", "if ($Extension) { Confirm-Extension }", '"ffmpeg", "'].map((part) => driver.indexOf(part));
  assert.ok(order[0] > 0 && order[0] < order[1] && order[1] < order[2], order.join());
  const engine = driver.slice(driver.indexOf("function Confirm-Engine"), driver.indexOf("function Get-UnpackedId"));
  assert.match(engine, /\$script:proc\.Modules/, "it asks the running process, not the folder");
  assert.match(engine, /if \(\$hash -ne \$EngineHash\) \{ throw /);
  assert.match(driver, /\$ownTempWithoutShortNames = Join-Path \(\[Environment\]::GetFolderPath\("LocalApplicationData"\)\) "Temp"/, "the engine loads no extension from a short path, and Ardia turns control off in a folder others can write to");
  assert.match(workflow, /"ENGINE_HASH=\$\(\(Get-FileHash -LiteralPath "\$engine\/chrome\.dll"/);
  assert.match(workflow, /-EngineHash \$env:ENGINE_HASH -Extension "\$env:EXTENSION"/);
  assert.match(workflow, /assemble-gpui\.ps1 -Engine \$engine /);
});

test("the driver works out an extension's id from its key as Chromium does", { skip: spawnSync("pwsh", ["-v"]).error && "needs pwsh" }, () => {
  const settings = fileURLToPath(new URL("../../crates/ardia-app/resources/extensions/ublock-lite-settings", import.meta.url));
  const made = driver.slice(driver.indexOf("function Get-UnpackedId"), driver.indexOf("function Confirm-Extension"));
  const done = spawnSync("pwsh", ["-NoProfile", "-Command", `${made}; Get-UnpackedId '${settings}'`], { encoding: "utf8" });
  assert.equal(done.stdout.trim(), "bnjeokpoejhioagiokhkhmdogkhbnbki", done.stderr);
});
