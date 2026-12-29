import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import "../../lib/scratch-git.mjs";

const script = fileURLToPath(new URL("./film-windows", import.meta.url));
const driver = readFileSync(new URL("../film-windows.ps1", import.meta.url), "utf8");
const secondDisplay = fileURLToPath(new URL("../../build/windows/second-display.ps1", import.meta.url));
const workflow = readFileSync(new URL("../../../.github/workflows/maintenance.yml", import.meta.url), "utf8").split("\n  film:")[1].split("\n  merged:")[0];
const engineCi = readFileSync(new URL("../../../.github/workflows/engine.yml", import.meta.url), "utf8");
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
const TRUSTED = "trusted engine-dev-win-x64 extension.tar.gz film-windows/long/ second-display.ps1";
const windows = process.platform === "win32";
const noPwsh = spawnSync("pwsh", ["-v"]).error && "needs pwsh";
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
  assert.deepEqual(parse('setting mouseShortcuts {"a b": ["mouse:middle"]}\n\nkey ctrl+shift+l\nclick 95,400 middle\ntype two words\npress page:4,5\nrelease\nwheel window:130,360 down 3\nkey win+shift+rightbracket\nlaunch\nlaunch ardia://settings/tabs https://example.com/\n'), [
    ["setting", 'mouseShortcuts {"a b": ["mouse:middle"]}'],
    ["key", "ctrl+shift+l"],
    ["click", "95,400 middle"],
    ["type", "two words"],
    ["press", "page:4,5"],
    ["release", ""],
    ["wheel", "window:130,360 down 3"],
    ["key", "win+shift+rightbracket"],
    ["launch", ""],
    ["launch", "ardia://settings/tabs https://example.com/"],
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
  assert.match(parse('launch "a b"'), /launch can't take/);
  assert.match(parse("wait 100\nwait 100"), /keep it under 180 s/);
  assert.match(parse("setting theme 1"), /no steps to film/);
});

test("the Windows driver runs every step the script accepts, and no other", () => {
  const block = driver.slice(driver.indexOf("switch ($verb) {"), driver.indexOf("default { throw"));
  const handled = [...block.matchAll(/^\s+"([a-z]+)" \{/gm)].map(([, verb]) => verb).sort();
  assert.deepEqual(handled, parse());
});

test("each side runs the engine its own commit pins, read before the engine is fetched", () => {
  assert.match(workflow, /^            \/scripts\/dev\/film-windows\.ps1$/m);
  assert.match(workflow, /gh run download \$build.run --name unsigned-windows-x64/);
  assert.doesNotMatch(workflow, /ardia_app_host\.dll\.zst/);
  const pinned = workflow.indexOf("contents/engine/windows/prebuilt.json?ref=$($build.sha)");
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
  const files = [".github/workflows/maintenance.yml", "scripts/dev/film-windows.ps1"];
  const write = (text) => files.forEach((file) => writeFileSync(join(clone, file), text));
  const commit = (...asked) => ran("python3", ["-c", `
import importlib.machinery, importlib.util, os, sys
sys.dont_write_bytecode = True
os.environ.update({f"GIT_{who}_{what}": "t@example.com" for who in ("AUTHOR", "COMMITTER") for what in ("NAME", "EMAIL")})
loader = importlib.machinery.SourceFileLoader("film", "scripts/dev/agent/film-windows")
film = importlib.util.module_from_spec(importlib.util.spec_from_loader("film", loader))
loader.exec_module(film)
engine, long, displays = (word in sys.argv for word in ("engine", "long", "displays"))
print(film.scratch_commit("wait 1\\n", {"before": {}, "after": {"engine": {}} if engine else {}}, b"" if engine or long or displays else b"\\x1f\\x8b\\r\\n\\x00\\xff", 120 if long else None, None, 2 if displays else None))
`, ...asked], clone);
  git(root, "init", "-q", "--bare", "-b", "main", origin);
  git(root, "init", "-q", "-b", "main", clone);
  for (const folder of [".github/workflows", "scripts/build/windows", "scripts/dev/agent"]) mkdirSync(join(clone, folder), { recursive: true });
  copyFileSync(script, join(clone, "scripts/dev/agent/film-windows"));
  mkdirSync(join(clone, "scripts/lib"), { recursive: true });
  copyFileSync(fileURLToPath(new URL("../../lib/git-fetch", import.meta.url)), join(clone, "scripts/lib/git-fetch"));
  git(clone, "remote", "add", "origin", origin);
  git(clone, "add", ".");
  git(clone, "commit", "-qm", "main without a recorder");
  git(clone, "push", "-q", "origin", "main");
  assert.match(commit().stderr, /main has no \.github\/workflows\/maintenance\.yml yet/);
  write("an older recorder");
  git(clone, "add", ".");
  git(clone, "commit", "-qm", "main with an older recorder");
  git(clone, "push", "-q", "origin", "main");
  assert.match(commit().stderr, /can't take another extension yet.*nothing was pushed/);
  assert.match(commit("engine").stderr, /can't take another engine yet.*nothing was pushed/);
  assert.match(commit("long").stderr, /can't take a long film yet.*nothing was pushed/);
  assert.match(commit("displays").stderr, /can't take two displays yet.*nothing was pushed/);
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
  const minutesOf = (made) => JSON.parse(git(clone, "show", `${made}:film-windows/plan.json`)).minutes;
  assert.deepEqual([minutesOf(filmed), minutesOf(commit("long").stdout.trim())], [undefined, 120]);
  const planOf = (made) => JSON.parse(git(clone, "show", `${made}:film-windows/plan.json`));
  assert.deepEqual([planOf(filmed), planOf(commit("displays").stdout.trim())], [{ before: {}, after: {} }, { before: {}, after: {}, displays: 2 }]);
});

const film = (t, scenario, ...flags) => {
  const file = join(scratch(t), "scenario.txt");
  writeFileSync(file, scenario);
  return python(`
sys.argv[1:] = [*sys.argv[2:], "--scenario", sys.argv[1], "--out", "film.mp4", "--dry-run"]
film.out = lambda *command, **options: "a" * 40
film.pick = lambda after, before: ({"run": 1, "sha": "b" * 40}, {"run": 2, "sha": "a" * 40})
film.main()
`, file, ...flags);
};

test("a scenario waits longer than 3 minutes only with --minutes, and never longer than that allows", (t) => {
  assert.equal(film(t, "wait 100\nwait 80\n").status, 0);
  assert.match(film(t, "wait 100\nwait 81\n").stderr, /waits 181 s; keep it under 180 s, or allow more with --minutes \(at most 180\)/);
  const long = film(t, "wait 7000\nshot slept\nwait 200\n", "--minutes", "120");
  assert.equal(long.status, 0, long.stderr);
  assert.match(long.stdout, /; waits up to 120 minutes$/m);
  assert.match(film(t, "wait 7201\n", "--minutes", "120").stderr, /waits 7201 s; keep it under 7200 s/);
  for (const minutes of ["-5", "0", "3", "181", "100000"]) assert.match(film(t, "wait 1\n", `--minutes=${minutes}`).stderr, new RegExp(`takes at most 180, not ${minutes}`), minutes);
  for (const minutes of ["2h", "1.5", ""]) assert.match(film(t, "wait 1\n", `--minutes=${minutes}`).stderr, /invalid int value/, minutes);
  assert.equal(film(t, "wait 61\n".repeat(16), "--minutes", "60").status, 0);
  assert.match(film(t, "wait 61\n".repeat(17), "--minutes", "60").stderr, /the video would show 187 s of waits/);
  assert.match(film(t, "wait 60\n".repeat(4), "--minutes", "60").stderr, /the video would show 240 s of waits/);
});

test("the workflow stops a normal film after 25 minutes and a long one soon after its own limit", { skip: noPwsh }, (t) => {
  const step = workflow.match(/ {6}- name: How long it may take\n[^]*?\n {8}run: \|\n((?: {10}.*\n)+)/)[1].replace(/^ {10}/gm, "");
  const [short, long, refused] = ["film-windows/abc", "film-windows/long/abc", "refused"];
  const cases = [
    [short, { before: {} }, "film=25 long=false"],
    [long, { minutes: 120 }, "film=132 long=true"],
    [long, { minutes: 180 }, "film=192 long=true"],
    ...[0, 3, 181, 100000, "120", 5.5, [5]].map((minutes) => [long, { minutes }, refused]),
    [long, {}, refused],
    [short, { minutes: 120 }, refused],
  ];
  const dir = scratch(t);
  mkdirSync(join(dir, "film-windows"));
  writeFileSync(join(dir, "cases.json"), JSON.stringify(cases.map(([ref, plan]) => ({ ref, plan: JSON.stringify(plan) }))));
  const done = spawnSync("pwsh", ["-NoProfile", "-Command", `
$ErrorActionPreference = "Stop"
foreach ($case in Get-Content -Raw cases.json | ConvertFrom-Json) {
  Set-Content film-windows/plan.json $case.plan; Set-Content output "" -NoNewline
  $env:GITHUB_REF_NAME = $case.ref; $env:GITHUB_OUTPUT = "output"
  try { & { ${step} }; Write-Output ((Get-Content output) -join " ") } catch { Write-Output "refused" }
}`], { cwd: dir, encoding: "utf8" });
  assert.equal(done.status, 0, done.stderr);
  assert.deepEqual(done.stdout.trim().split(/\r?\n/).map((said, at) => [...cases[at].slice(0, 2), said]), cases);
});

test("the film workflow's job and film step have those limits, whatever branch starts it", () => {
  assert.match(workflow, /^    timeout-minutes: \$\{\{ startsWith\(github\.ref_name, 'film-windows\/long\/'\) && 215 \|\| 25 \}\}$/m);
  assert.match(workflow, /^      - name: Film\n        timeout-minutes: \$\{\{ fromJSON\(steps\.limit\.outputs\.film\) \}\}$/m);
});

const waiting = (seconds, { cut = true, closesAfter = 1e9 } = {}) => {
  const made = driver.slice(driver.indexOf("function Wait-Step"), driver.indexOf("$recorder = $null\n$parts"));
  const done = spawnSync("pwsh", ["-NoProfile", "-Command", `
$ErrorActionPreference = "Stop"
$CutLongWaits = $${cut}; $script:now = [datetime]"2026-01-01"; $first = $script:now; $script:filmed = 0; $script:filming = $true
$script:proc = [pscustomobject]@{ HasExited = $false }
function Get-Date { $script:now }
function Rest([int]$ms) { $script:now = $script:now.AddMilliseconds($ms); if ($script:filming) { $script:filmed += $ms }; if (($script:now - $first).TotalSeconds -ge ${closesAfter}) { $script:proc.HasExited = $true } }
function Say([string]$text) { Rest 50; Write-Output $text }
function State { "Ardia closed by itself" }
function Stop-Recorder { $script:filming = $false }
function Start-Recorder { $script:filming = $true; Rest 1500 }
${made}
try { Wait-Step ${seconds} } catch { Write-Output "threw: $_" }
Write-Output "took $([int]($script:now - $first).TotalSeconds) filmed $($script:filmed) ms, filming $($script:filming)"
`], { encoding: "utf8" });
  assert.equal(done.status, 0, done.stderr);
  return done.stdout.trim().split(/\r?\n/);
};

test("a long wait takes its full time, shows only its ends, and stops when Ardia closes", { skip: noPwsh }, () => {
  assert.deepEqual(waiting(7200), ["waiting 2:00:00, left out here up to its last 5 seconds", "the last 5 seconds of 2:00:00", "took 7200 filmed 9900 ms, filming True"]);
  const counted = Number(python("print(film.KEPT_OF_A_CUT_WAIT)").stdout) * 1000;
  assert.ok(counted >= 9900 + 1000, "the script counts a second more than a cut wait shows, for the time a recorder takes to start and stop");
  assert.deepEqual(waiting(60), ["took 60 filmed 60000 ms, filming True"], "a short wait is filmed whole");
  assert.deepEqual(waiting(170, { cut: false }), ["took 170 filmed 170000 ms, filming True"], "so is every wait of a normal film");
  assert.deepEqual(waiting(7200, { closesAfter: 600 }).slice(1), ["threw: Ardia closed by itself during a wait of 2:00:00", "took 601 filmed 4950 ms, filming False"]);
});

const watching = (answers, minutes = 0) => python(`
answers = json.loads(sys.argv[1])
clock = [0]
film.time.time = lambda: clock[0]
def pause(seconds):
    clock[0] += seconds
film.time.sleep = pause
def api(path):
    answer = answers.pop(0) if len(answers) > 1 else answers[0]
    if answer == "down":
        film.fail("GitHub is down")
    if answer == "stop":
        sys.exit("told to stop")
    return {"workflow_runs": [{"id": 9, "status": answer, "html_url": "URL"}] if answer else []}
film.api = api
def out(*command, **options):
    if command[1] == "ls-remote":
        return "" if "never pushed" in answers else "commit"
    print("ran", *command)
film.out = out
try:
    print(film.wait_for("b", ${minutes})["status"], clock[0])
except BaseException as problem:
    print(problem, clock[0])
    film.cancel("b")
`, JSON.stringify(answers));

test("the script waits for a long film, forgives GitHub a short outage and cancels a run it gives up on", () => {
  assert.equal(watching(["", "in_progress", "completed"]).stdout, "completed 180\n");
  assert.equal(watching(["in_progress", "down", "down", "completed"], 120).stdout, "completed 1200\n");
  assert.equal(watching(["in_progress"]).stdout, "film-windows: the film run on b didn't finish in 30 minutes 1800\nran gh run cancel 9 -R ardia-browser/ardia\n");
  assert.equal(watching(["in_progress"], 120).stdout, "film-windows: the film run on b didn't finish in 160 minutes 9600\nran gh run cancel 9 -R ardia-browser/ardia\n");
  const down = watching(["down"]);
  assert.equal(down.stdout, "film-windows: GitHub is down 300\n");
  assert.match(down.stderr, /the run on b may still be going, so cancel it by hand \(film-windows: GitHub is down\)/);
});

test("a stop reaches the run at any moment: while GitHub is asked, and before it lists the run", () => {
  const cancelled = "ran gh run cancel 9 -R ardia-browser/ardia\n";
  assert.equal(watching(["in_progress", "stop", "in_progress"], 120).stdout, `told to stop 600\n${cancelled}`);
  const early = watching(["stop", "", "down", "", "queued"]);
  assert.equal(early.stdout, `told to stop 60\n${cancelled}`);
  assert.doesNotMatch(early.stderr, /by hand/);
  assert.match(watching(["stop", ""]).stderr, /may still be going, so cancel it by hand \(GitHub lists no run for it\)/);
  assert.deepEqual([watching(["stop", "never pushed"]).stdout, watching(["stop", "never pushed"]).stderr], ["told to stop 60\n", ""], "nothing runs when the push itself failed");
  const source = readFileSync(script, "utf8");
  assert.match(source, /        try:\n            out\("git", "push", "origin", f"\{commit\}:refs\/heads\/\{branch\}"\)\n            run = wait_for\(/);
});

test("two displays are asked for by name, and nothing else is a number of displays", (t) => {
  assert.match(film(t, "wait 1", "--displays", "2").stdout, /^1 steps; .*; two displays\n$/);
  assert.doesNotMatch(film(t, "wait 1").stdout, /displays/);
  for (const other of ["1", "3", "two"]) assert.match(film(t, "wait 1", "--displays", other).stderr, /invalid/, other);
});

test("a second display is added before the driver measures the screen, and never outside GitHub's own machines", () => {
  const order = [".displays -eq 2) { & (Join-Path $PSScriptRoot \"..\\build\\windows\\second-display.ps1\") }", "$screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds", "Start-Process $exe -RedirectStandardInput"].map((part) => driver.indexOf(part));
  assert.ok(order.every((at, i) => at > (order[i - 1] ?? 0)), order.join());
  const source = readFileSync(secondDisplay, "utf8");
  const steps = ["github-hosted", "Invoke-WebRequest", "$found -ne $sha256", "Expand-Archive", '$signed.Status -ne "Valid"', "[RootDevice]::Install("].map((part) => source.indexOf(part));
  assert.ok(steps.every((at, i) => at > (steps[i - 1] ?? 0)), steps.join());
  assert.match(source, /^\$sha256 = "[0-9a-f]{64}"$/m);
});

test("the script for a second display stops at once anywhere else", { skip: noPwsh }, (t) => {
  for (const place of ["", "self-hosted"]) {
    const done = spawnSync("pwsh", ["-NoProfile", "-File", secondDisplay], { encoding: "utf8", env: { ...process.env, RUNNER_ENVIRONMENT: place, RUNNER_TEMP: scratch(t) } });
    assert.notEqual(done.status, 0);
    assert.match(done.stderr, /only runs on GitHub's own/, place);
  }
});

test("state describes the window in front itself, such as a file dialog, and only names the one it belongs to", () => {
  const shown = driver.slice(driver.indexOf("public static string InFront("), driver.indexOf("public static void Front("));
  assert.match(shown, /var front = GetForegroundWindow\(\);/);
  for (const about of ["GetWindowThreadProcessId(front,", "GetWindowRect(front,", "IsZoomed(front)", '" window " + Title(front)']) assert.ok(shown.includes(about), about);
  assert.deepEqual(shown.match(/\(owner[,)]/g), ["(owner)"], "the owner is only named");
});

test("shots and moves reach the whole desktop", () => {
  assert.match(driver, /CopyFromScreen\(\$desktop\.X, \$desktop\.Y, 0, 0, \$bitmap\.Size\)/);
  assert.match(driver, /Mouse\(0xC001u, Absolute\(x - GetSystemMetrics\(76\), GetSystemMetrics\(78\)\), Absolute\(y - GetSystemMetrics\(77\), GetSystemMetrics\(79\)\), 0\)/);
});

test("help names every step", () => {
  const help = spawnSync("python3", [script, "--help"], { encoding: "utf8" }).stdout;
  for (const verb of parse()) assert.match(help, new RegExp(`\\b${verb}\\b`), verb);
});

const engineOf = (run, artifacts) => python(`
answers = json.loads(sys.argv[1])
film.api = lambda path: answers["artifacts" if "/artifacts" in path else "run"]
print(json.dumps(film.engine_of(7)))
`, JSON.stringify({ run: { id: 7, head_sha: "abc", path: ".github/workflows/engine.yml", event: "workflow_dispatch", head_repository: { full_name: "ardia-browser/ardia" }, ...run }, artifacts: { artifacts } }));

test("an engine comes only from an Engine CI run started by hand here that still has one", () => {
  assert.deepEqual(JSON.parse(engineOf({}, [{ expired: false }]).stdout), { run: 7, sha: "abc" });
  for (const run of [{ path: ".github/workflows/ci.yml" }, { event: "pull_request" }, { head_repository: { full_name: "someone/ardia" } }]) {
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
  for (const rule of ['$run.path -ne ".github/workflows/engine.yml"', '$run.event -ne "workflow_dispatch"', "$run.head_repository.full_name -ne $env:GH_REPO", "$run.head_sha -ne $build.engine.sha"]) {
    assert.ok(workflow.includes(rule) && workflow.indexOf(rule) < fetched, rule);
  }
});

test("the files that become public are named before anything is pushed", () => {
  const source = readFileSync(script, "utf8");
  const listed = source.indexOf('print(f"on a public branch: ');
  assert.ok(listed > 0 && listed < source.indexOf("    if asked.dry_run:\n        return") && listed < source.indexOf('out("git", "push", "origin"'));
});

test("the film starts only after the running Ardia showed the engine and the extension it was given", () => {
  const order = ["if ($EngineHash) { Confirm-Engine }", "if ($Extension) { Confirm-Extension }", "  Start-Recorder\n  Next-Step"].map((part) => driver.indexOf(part));
  assert.ok(order[0] > 0 && order[0] < order[1] && order[1] < order[2], order.join());
  const engine = driver.slice(driver.indexOf("function Confirm-Engine"), driver.indexOf("function Get-UnpackedId"));
  assert.match(engine, /\$script:proc\.Modules/, "it asks the running process, not the folder");
  assert.match(engine, /if \(\$hash -ne \$EngineHash\) \{ throw /);
  assert.match(driver, /\$ownTempWithoutShortNames = Join-Path \(\[Environment\]::GetFolderPath\("LocalApplicationData"\)\) "Temp"/, "the engine loads no extension from a short path, and Ardia turns control off in a folder others can write to");
  assert.match(workflow, /"ENGINE_HASH=\$\(\(Get-FileHash -LiteralPath "\$engine\/chrome\.dll"/);
  assert.match(workflow, /-EngineHash \$env:ENGINE_HASH -Extension "\$env:EXTENSION"/);
  assert.match(workflow, /windows-script\.ps1 assemble\) -Engine \$engine /);
});

test("the driver works out an extension's id from its key as Chromium does", { skip: spawnSync("pwsh", ["-v"]).error && "needs pwsh" }, () => {
  const settings = fileURLToPath(new URL("../../../crates/app/resources/extensions/ublock-lite-settings", import.meta.url));
  const made = driver.slice(driver.indexOf("function Get-UnpackedId"), driver.indexOf("function Confirm-Extension"));
  const done = spawnSync("pwsh", ["-NoProfile", "-Command", `${made}; Get-UnpackedId '${settings}'`], { encoding: "utf8" });
  assert.equal(done.stdout.trim(), "bnjeokpoejhioagiokhkhmdogkhbnbki", done.stderr);
});

test("a Windows film gets the pinned ffmpeg, checked, or the same version from Chocolatey, and stops with any other", { skip: windows && "drives bash stubs" }, (t) => {
  const step = workflow.match(/ {6}- name: Tools\n[^]*?\n {8}run: \|\n((?: {10}.*\n)+)/);
  assert.match(step[0], /^ {10}FFMPEG: '\d+\.\d+'\n {10}FFMPEG_SHA256: [0-9a-f]{64}$/m);
  const run = ({ content = "archive", has = "zstd", offline = false, version = "7.3" } = {}) => {
    const dir = scratch(t);
    const chocolatey = join(dir, "chocolatey");
    mkdirSync(chocolatey);
    const stub = (name, body) => writeFileSync(join(dir, name), `#!/bin/bash\n${body}\n`, { mode: 0o755 });
    const makes = (path) => `mkdir -p "$(dirname "${path}")"; printf '#!/bin/bash\\necho "ffmpeg version ${version}-essentials_build"\\n' > "${path}"; chmod +x "${path}"`;
    stub("curl", offline ? "exit 6" : `while [ "$1" != -o ]; do shift; done; printf %s "${content}" > "$2"; echo "curl $3" >> "${dir}/log"`);
    stub("sha256sum", 'exec shasum -a 256 "$@"');
    stub("7z", `echo "7z $*" >> "${dir}/log"; for one in "$@"; do case "$one" in -o*) to="\${one#-o}" ;; esac; done; ${makes("${to:-.}/ffmpeg.exe")}`);
    stub("cygpath", 'echo "$2"');
    stub("choco", `echo "choco $*" >> "${dir}/log"; ${makes(join(chocolatey, "ffmpeg.exe"))}`);
    for (const name of has.split(" ").filter(Boolean)) stub(name, "echo another version");
    for (const name of ["bash", "cat", "chmod", "dirname", "grep", "mkdir", "perl", "shasum"]) symlinkSync(spawnSync("bash", ["-c", `type -P ${name}`], { encoding: "utf8" }).stdout.trim(), join(dir, name));
    for (const name of ["log", "path"]) writeFileSync(join(dir, name), "");
    const ran = spawnSync("/bin/bash", ["--noprofile", "--norc", "-eo", "pipefail", "-c", step[1].replace(/^ {10}/gm, "").replace("/c/ProgramData/chocolatey/bin", chocolatey)], {
      cwd: dir,
      encoding: "utf8",
      env: { PATH: dir, RUNNER_TEMP: dir, GITHUB_PATH: join(dir, "path"), FFMPEG: "7.3", FFMPEG_SHA256: createHash("sha256").update("archive").digest("hex") },
    });
    const lines = (name) => readFileSync(join(dir, name), "utf8").trim().split("\n").filter(Boolean).map((line) => line.replace(realpathSync(dir), "TEMP").replace(dir, "TEMP"));
    return { ok: ran.status === 0, said: ran.stdout + ran.stderr, log: lines("log"), path: lines("path") };
  };
  const download = "curl https://github.com/GyanD/codexffmpeg/releases/download/7.3/ffmpeg-7.3-essentials_build.7z";
  const unpack = "7z e -y -bso0 -otools ffmpeg.7z */bin/ffmpeg.exe";
  const install = "choco install -y ffmpeg --version 7.3.0 --allow-downgrade --no-progress --limit-output";
  for (const has of ["zstd", "zstd ffmpeg"]) {
    const fresh = run({ has });
    assert.deepEqual([fresh.ok, fresh.log, fresh.path], [true, [download, unpack], ["TEMP/chocolatey", "TEMP/tools"]], `${has}: the runner puts the last folder first, so the pinned one is used: ${fresh.said}`);
  }
  const altered = run({ content: "altered" });
  assert.deepEqual([altered.ok, altered.log, altered.path], [false, [download], ["TEMP/chocolatey"]], "it isn't even unpacked");
  const offline = run({ offline: true });
  assert.deepEqual([offline.ok, offline.log, offline.path], [true, [install], ["TEMP/chocolatey"]], offline.said);
  assert.match(offline.said, /::warning::/);
  for (const from of [{}, { offline: true }]) assert.equal(run({ ...from, version: "7.31" }).ok, false, "another version stops the film");
  assert.equal(run({ has: "" }).log[0], download);
});

const fixture = (name) => JSON.parse(readFileSync(new URL(`../../../crates/state/tests/fixtures/${name}.json`, import.meta.url), "utf8"));
const SCENE = { version: 12, windows: [{ id: "w-left" }], tabs: [{ id: "t-page", windowId: "w-left", url: "https://example.com/" }] };
const session = (t, content) => {
  const file = join(scratch(t), "scene.json");
  writeFileSync(file, typeof content === "string" ? content : JSON.stringify(content));
  const done = python(`
try:
    content, shown = film.read_session(pathlib.Path(sys.argv[1]))
    print(json.dumps({"session": json.loads(content), "shown": shown}))
except ValueError as problem:
    print(json.dumps(str(problem)))
`, file);
  assert.equal(done.status, 0, done.stderr);
  return JSON.parse(done.stdout);
};

test("a written scene becomes the session that state's film_scene test loads without losing a row", (t) => {
  assert.deepEqual(session(t, fixture("film-scene-written")).session, fixture("film-scene"));
});

test("what a scene leaves out is filled in, and an empty window order is rebuilt", (t) => {
  const { session: filled } = session(t, { ...SCENE, windowOrder: [], focusedWindowId: "w-left" });
  assert.deepEqual(filled.windows, [{ profileId: "default", tabIds: ["t-page"], id: "w-left", createdAt: 1, activeTabIds: { default: "t-page" } }]);
  assert.deepEqual([filled.windowOrder, filled.focusedWindowId], [["w-left"], "w-left"]);
  assert.deepEqual(session(t, { ...SCENE, windowOrder: [] }).session.focusedWindowId, "w-left");
  assert.equal(filled.tabs[0].profileId, "default");
});

test("every address, title and name that becomes public is shown", (t) => {
  const tabs = [{ ...SCENE.tabs[0], title: "My title", customTitle: "My name for it", pinnedUrl: "https://pinned.example/" }];
  const { shown } = session(t, { ...SCENE, tabs, groups: [{ id: "g", name: "My folder", tabIds: ["t-page"] }], profiles: { work: { name: "My work" } }, settings: { homePage: "https://home.example/" } });
  assert.deepEqual(shown, ["https://example.com/", "https://home.example/", "https://pinned.example/", '"My folder"', '"My name for it"', '"My title"', '"My work"', '"Personal"', '"default"', '"g"', '"homePage"', '"t-page"', '"w-left"', '"work"']);
});

test("a text anywhere else in the scene is shown too", (t) => {
  const tabs = [{ ...SCENE.tabs[0], pin: { as: "tile", folder: { id: "f-written", name: "My Top App folder" } }, pinKey: "my-key" }];
  const settings = { searchName: "My \"own\" search", zoomBySite: { "mine.example": 2 } };
  assert.deepEqual(session(t, { ...SCENE, tabs, settings }).shown, ["https://example.com/", '"My Top App folder"', String.raw`"My \"own\" search"`, '"Personal"', '"default"', '"f-written"', '"mine.example"', '"my-key"', '"searchName"', '"t-page"', '"w-left"', '"zoomBySite"']);
});

test("an address without slashes, or without a scheme, is shown too", (t) => {
  const tabs = [{ ...SCENE.tabs[0], url: "mailto:person@internal.example", pinnedUrl: "internal.example/page" }];
  assert.deepEqual(session(t, { ...SCENE, tabs, settings: { homePage: "tel:123" } }).shown, ["internal.example/page", "mailto:person@internal.example", "tel:123", '"Personal"', '"default"', '"homePage"', '"t-page"', '"w-left"']);
});

test("the versions a scene may have are the ones Ardia's loader reads", () => {
  const rules = readFileSync(new URL("../../../crates/state/src/persistence/migrations.rs", import.meta.url), "utf8");
  const bound = (name) => Number(rules.match(new RegExp(`pub const ${name}: u64 = (\\d+);`))[1]);
  const [oldest, newest] = JSON.parse(python("print(json.dumps([film.SCENE_VERSIONS[0], film.SCENE_VERSIONS[-1]]))").stdout);
  assert.deepEqual([oldest, newest], [bound("OLDEST_SESSION_VERSION"), bound("SESSION_VERSION")]);
});

test("a real session is refused, also when only its rows give it away", (t) => {
  const real = fixture("session-v12");
  assert.match(session(t, real), /^it has cleanedTabs, closedGroups, .*like a real session/);
  const stripped = Object.fromEntries(Object.keys(fixture("film-scene")).map((key) => [key, real[key]]));
  assert.match(session(t, stripped), /^one of its (windows|tabs) has .*like a real session/);
  for (const [field, value] of [["favicon", "https://example.com/i.ico"], ["lastActiveAt", 1], ["customIcon", "x"], ["containerId", "c"]]) {
    assert.match(session(t, { ...SCENE, tabs: [{ ...SCENE.tabs[0], [field]: value }] }), new RegExp(`^one of its tabs has ${field}, like a real session`));
  }
  assert.match(session(t, { ...SCENE, profiles: { default: { name: "Me", dataId: "x" } } }), /^one of its profiles has dataId/);
  const [tab] = real.tabs.filter((one) => !one.pin);
  const window = real.windows[0].id;
  assert.match(session(t, { version: 12, windows: [{ id: window }], tabs: [{ id: tab.id, windowId: window, url: tab.url }] }), /is an id Ardia made, so this comes from a real session/);
});

test("a secret is refused, also when the file writes it with JSON escapes", (t) => {
  const token = `ghp_${"a".repeat(36)}`;
  const escaped = [...token].map((letter) => `\\u${letter.charCodeAt(0).toString(16).padStart(4, "0")}`).join("");
  for (const written of [token, escaped]) {
    assert.match(session(t, JSON.stringify(SCENE).replace("https://example.com/", `https://example.com/?k=${written}`)), /looks like it holds a secret/);
  }
});

const split = (...slots) => ({ splits: [{ id: "s", windowId: "w-left", orientation: "horizontal", slots }] });
const FULL = {
  version: 12,
  windows: [{ id: "w-left" }, { id: "w-right" }],
  profiles: { work: { name: "Work" } },
  tabs: [
    ...["t-page", "t-next", "t-third", "t-fourth"].map((id) => ({ id, windowId: "w-left" })),
    { id: "t-pinned", windowId: "w-left", pin: { as: "tile" } },
    { id: "t-work", windowId: "w-left", profileId: "work" },
    { id: "t-other", windowId: "w-right" },
  ],
};

test("a split without sizes gets even ones, and an empty field counts as left out", (t) => {
  const slots = (...given) => session(t, { ...FULL, ...split(...given) }).session.splits[0].slots;
  assert.deepEqual(slots({ tabId: "t-page" }, { tabId: "t-next", size: null }), [{ size: 0.5, tabId: "t-page" }, { size: 0.5, tabId: "t-next" }]);
  assert.deepEqual(slots({ tabId: "t-page", size: 2 }, { stack: ["t-next", "t-third"], size: 1 }), [{ size: 2, tabId: "t-page" }, { size: 1, stack: ["t-next", "t-third"] }]);
  const groups = [{ id: "g", tabIds: ["t-page", "t-next"], parentId: null, color: null }, { id: "h", tabIds: ["t-next"], parentId: "g" }];
  assert.deepEqual(session(t, { ...FULL, groups, splits: null }).session.groups.map((group) => [group.id, group.parentId, group.tabIds]), [["g", undefined, ["t-page", "t-next"]], ["h", "g", ["t-next"]]]);
  assert.deepEqual(session(t, { ...FULL, settings: { homePage: null } }).session.settings, { homePage: null });
});

test("a scene that Ardia would drop a part of is refused, with the reason", (t) => {
  const refused = [
    [/^no readable session/, "{"],
    [/^it needs windows$/, { version: 12, tabs: [] }],
    [/^it needs a window$/, { ...SCENE, windows: [], tabs: [] }],
    [/^each of its tabs needs an id of its own/, { ...SCENE, tabs: [{ windowId: "w-left" }] }],
    [/^each of its tabs needs an id of its own/, { ...SCENE, tabs: [...SCENE.tabs, ...SCENE.tabs] }],
    [/^t-page needs the id of one of its windows and profiles/, { ...SCENE, tabs: [{ ...SCENE.tabs[0], windowId: "w-gone" }] }],
    [/^t-page needs the id of one of its windows and profiles/, { ...SCENE, tabs: [{ ...SCENE.tabs[0], profileId: "gone" }] }],
    [/^w-left names a tab that isn't in it, or leaves one out/, { ...SCENE, windows: [{ id: "w-left", tabIds: [] }] }],
    [/^w-left names a tab that isn't in it, or leaves one out/, { ...SCENE, windows: [{ id: "w-left", activeTabIds: { default: "t-gone" } }] }],
    [/^it isn't a scene Ardia can start from/, { ...SCENE, groups: [{ id: "g", tabIds: ["t-gone"] }] }],
    [/^it isn't a scene Ardia can start from/, { ...SCENE, groups: [{ id: "g", tabIds: [] }] }],
    [/^s needs an orientation, horizontal or vertical, and two or three tabs of its window/, { ...SCENE, splits: [{ id: "s", windowId: "w-left", orientation: "horizontal", slots: [{ size: 1, tabId: "t-page" }] }] }],
    ...[1, 13, "12", 12.5, true].map((version) => [/^its version has to be a number from 2 to 12/, { ...SCENE, version }]),
    [/^the profile work has another id inside it/, { ...SCENE, profiles: { work: { id: "other", name: "Work" } } }],
    [/^w-empty needs a tab/, { ...SCENE, windows: [...SCENE.windows, { id: "w-empty" }] }],
    ...[
      [/^g holds a pinned tab, or a tab of another window or profile/, [{ tabIds: ["t-other"] }, { tabIds: ["t-pinned"] }, { tabIds: ["t-page", "t-work"] }].map((row) => ({ groups: [{ id: "g", windowId: "w-left", ...row }] }))],
      [/^g names a folder that isn't there, is in another window or profile, or is inside it/, [
        { groups: [{ id: "g", tabIds: ["t-page"], parentId: "g-gone" }] },
        { groups: [{ id: "g", tabIds: ["t-page"], parentId: "g" }] },
        { groups: [{ id: "g", tabIds: ["t-page"], parentId: "h" }, { id: "h", tabIds: ["t-other"] }] },
        { groups: [{ id: "g", tabIds: ["t-page"], parentId: "h" }, { id: "h", tabIds: ["t-next"], parentId: "g" }] },
      ]],
      [/^t-page is in two folders that aren't inside each other/, [{ groups: [{ id: "g", tabIds: ["t-page"] }, { id: "h", tabIds: ["t-page"] }] }]],
      [/^s needs an orientation, horizontal or vertical, and two or three tabs of its window/, [["t-page", "t-other"], ["t-page", "t-next", "t-third", "t-fourth"]].map((panes) => split(...panes.map((tabId) => ({ tabId }))))],
      [/^s needs tabs of one profile, each in one place only, and two in a stack/, [
        split({ tabId: "t-page" }, { tabId: "t-work" }),
        split({ tabId: "t-page" }, { tabId: "t-page" }),
        split({ tabId: "t-page" }, { stack: ["t-next"] }),
        split({ tabId: "t-page", stack: ["t-next", "t-third"] }, { tabId: "t-fourth" }),
      ]],
      [/^r needs tabs of one profile, each in one place only/, [{ splits: [...split({ tabId: "t-page" }, { tabId: "t-next" }).splits, { ...split({ tabId: "t-next" }, { tabId: "t-third" }).splits[0], id: "r" }] }]],
      [/^s has a size that isn't a number above 0/, [0, -1, "1", true].map((size) => split({ tabId: "t-page", size }, { tabId: "t-next" }))],
    ].flatMap(([reason, scenes]) => scenes.map((scene) => [reason, { ...FULL, ...scene }])),
    [/^s has a size that isn't a number above 0/, JSON.stringify({ ...FULL, ...split({ tabId: "t-page", size: 7777 }, { tabId: "t-next" }) }).replace("7777", "1e999")],
    [/larger than 200 KB/, { ...SCENE, groups: [{ id: "g", tabIds: ["t-page"], name: "x".repeat(200_000) }] }],
  ];
  for (const [reason, scene] of refused) assert.match(session(t, scene), reason);
});

test("the workflow hands the scene to the driver, which lays it over its own first window and settings", () => {
  assert.equal(JSON.parse(python("print(json.dumps(film.SESSION))").stdout), "session.json");
  assert.match(workflow, /-Session \$\(if \(Test-Path film-windows\/session\.json\) \{ "film-windows\/session\.json" \} else \{ "" \}\)/);
  const order = ["$settings = @{", "$settings[$name] = $scene.settings[$name]", '$_[0] -eq "setting" }) { $name, $json', "$seed = @{", "$seed[$name] = $scene[$name]", "WriteAllText($sessionFile"].map((part) => driver.indexOf(part));
  assert.ok(order.every((at, i) => at > (order[i - 1] ?? 0)), order.join());
});

test("the driver writes the whole scene, and a setting step wins over the scene's settings", { skip: noPwsh }, (t) => {
  const file = join(scratch(t), "scene.json");
  const scene = fixture("film-scene");
  delete scene.windows[0].frame;
  const windows = scene.windows.map((window, i) => ({ incognito: false, sidebarOpen: true, ...(i ? {} : { frame: [8, 8, 1008, 688] }), ...window }));
  writeFileSync(file, JSON.stringify({ ...scene, settings: { ...scene.settings, peekModifier: "alt" } }));
  const body = driver.slice(driver.indexOf("$settings = @{"), driver.indexOf("if (-not (Test-Path -LiteralPath $sessionFile))"));
  const made = `$Session = '${file}'; $screen = @{ Width = 1024; Height = 768 }; $strip = 64; $steps = @(, @("setting", 'peekModifier "shift"')); ${body}; $seed | ConvertTo-Json -Depth 20 -Compress`;
  const done = spawnSync("pwsh", ["-NoProfile", "-Command", made], { encoding: "utf8" });
  const { settings, ...seed } = JSON.parse(done.stdout);
  for (const [key, value] of Object.entries({ ...scene, windows })) if (key !== "settings") assert.deepEqual(seed[key], value, key);
  assert.deepEqual([settings.peekModifier, settings.shareTabsAcrossWindows, settings.cliControl], ["shift", true, true]);
});
