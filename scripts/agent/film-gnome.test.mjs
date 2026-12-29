import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import "../lib/scratch-git.mjs";

const script = fileURLToPath(new URL("./film-gnome", import.meta.url));

function python(body, { env = {}, input = "" } = {}) {
  const load = `import importlib.machinery, importlib.util, json, pathlib, sys\nloader = importlib.machinery.SourceFileLoader("film", ${JSON.stringify(script)})\nfilm = importlib.util.module_from_spec(importlib.util.spec_from_loader("film", loader))\nloader.exec_module(film)\n`;
  const ran = spawnSync("python3", ["-I", "-B", "-c", load + body], { encoding: "utf8", input, timeout: 60_000, env: { ...process.env, ...env } });
  assert.equal(ran.status, 0, ran.stderr);
  return ran.stdout.trim();
}

const parse = (scenario) => JSON.parse(python(`
try:
    print(json.dumps(film.parse_scenario(sys.stdin.read())))
except film.Problem as problem:
    print(json.dumps(str(problem)))`, { input: scenario }));

function scratch(t) {
  const dir = mkdtempSync(join(tmpdir(), "film-gnome-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  return dir;
}

test("a scenario reads its settings first and then one step per line", () => {
  assert.deepEqual(parse('setting appearance "dark"\n\nplace ardia 120,110 1000x640\nclick ardia:-8,40 right\nwheel 10,20 down 3\nkey ctrl+comma\ntype two  words\nrelease\nscale 1.25\n'), [
    { appearance: "dark" },
    [["place", "ardia 120,110 1000x640"], ["click", "ardia:-8,40 right"], ["wheel", "10,20 down 3"], ["key", "ctrl+comma"], ["type", "two  words"], ["release", ""], ["scale", "1.25"]],
  ]);
});

test("a scenario that can't run is refused before a runner starts, with its line", () => {
  const wrong = {
    "wait 1\njump 3": /^line 2: no step called jump/,
    "focus firefox": /^line 1: focus can't take 'firefox'/,
    "click -5,10": /click can't take/,
    "key ctrl+nope": /key can't take/,
    "open file:///etc/hosts": /open can't take/,
    "shot ../out": /shot can't take/,
    'wait 1\nsetting appearance "dark"': /^line 2: settings come before the first step/,
    "setting appearance dark": /^line 1: setting needs JSON/,
    "wait 100\nwait 100": /keep it under 180 s/,
    "wait 100\nhold ctrl+w 100": /keep it under 180 s/,
    "hold ctrl+w": /hold can't take/,
    'setting appearance "dark"': /no steps to film/,
  };
  for (const [scenario, said] of Object.entries(wrong)) assert.match(parse(scenario), said, scenario);
});

test("help names every step, and the desktop can do each of them", () => {
  const help = spawnSync("python3", [script, "--help"], { encoding: "utf8" }).stdout;
  const [verbs, missing] = JSON.parse(python(`print(json.dumps([list(film.VERBS), [verb for verb in film.VERBS if verb != "setting" and not callable(getattr(film.Desktop, verb, None))]]))`));
  assert.deepEqual(missing, []);
  for (const verb of verbs) assert.match(help, new RegExp(`\\b${verb}\\b`), verb);
});

function gnome(t, steps, windows) {
  const dir = scratch(t);
  const [log, state] = [join(dir, "log"), join(dir, "windows.json")];
  writeFileSync(log, "");
  writeFileSync(state, JSON.stringify(windows));
  writeFileSync(join(dir, "gdbus"), `#!/usr/bin/env python3
import json, sys
code = sys.argv[-1]
if sys.argv[-1].endswith(".png"):
    open(code, "w").write("still")
    sys.exit()
open(${JSON.stringify(log)}, "a").write(code + "\\n")
if "move_resize_frame" in code and open(${JSON.stringify(log)}).read().count("move_resize_frame") == 3:
    windows = json.load(open(${JSON.stringify(state)}))
    windows[0]["frame"] = [int(value) for value in code.split("(true, ")[1].split(")")[0].split(",")]
    json.dump(windows, open(${JSON.stringify(state)}, "w"))
if "get_frame_rect" in code:
    print("(true, " + repr(open(${JSON.stringify(state)}).read()) + ")")
else:
    print("(true, '')")
`);
  chmodSync(join(dir, "gdbus"), 0o755);
  const said = python(`
import os
film.time.sleep = lambda seconds: None
clock = iter(range(10**6))
film.time.monotonic = lambda: next(clock)
desktop = film.Desktop(dict(os.environ), "after", "ardia", pathlib.Path(${JSON.stringify(dir)}))
for verb, value in json.loads(sys.stdin.read()):
    try:
        desktop.step(verb, value)
        print(json.dumps(None))
    except film.Problem as problem:
        print(json.dumps(str(problem)))`, { input: JSON.stringify(steps), env: { PATH: `${dir}:${process.env.PATH}` } });
  return { said: said.split("\n").map((line) => JSON.parse(line)), sent: readFileSync(log, "utf8") };
}

const ARDIA = { name: "ardia", frame: [120, 110, 1000, 640], focused: true };
const EDITOR = { name: "org.gnome.TextEditor", frame: [1180, 600, 380, 340], focused: false };

test("a click beside a window lands where that window is now", (t) => {
  const { said, sent } = gnome(t, [["click", "ardia:1008,120 right"], ["click", "5,6"]], [ARDIA, EDITOR]);
  assert.deepEqual(said, [null, null]);
  assert.match(sent, /notify_absolute_motion\(now, 1128, 230\);\s[^]*notify_button\(now, 3, 1\);\s[^]*notify_button\(now, 3, 0\);\s[^]*notify_absolute_motion\(now, 5, 6\);\s[^]*notify_button\(now, 1, 1\);/);
});

test("a chord is let go in the opposite order and typing keeps every space", (t) => {
  const { sent } = gnome(t, [["key", "ctrl+comma"], ["type", "a  b"]], [ARDIA]);
  const keys = [...sent.matchAll(/notify_keyval\(now, (\d+), ([01])\)/g)].map(([, key, down]) => `${key}${down === "1" ? "+" : "-"}`);
  assert.deepEqual(keys, ["65507+", "44+", "44-", "65507-", "97+", "97-", "32+", "32-", "32+", "32-", "98+", "98-"]);
});

test("a held chord stays down for its time before it is let go", (t) => {
  const { said, sent } = gnome(t, [["hold", "ctrl+w 0.2"]], [ARDIA]);
  assert.deepEqual(said, [null]);
  const keys = [...sent.matchAll(/notify_keyval\(now, (\d+), ([01])\)/g)].map(([, key, down]) => `${key}${down === "1" ? "+" : "-"}`);
  assert.deepEqual(keys, ["65507+", "119+", "119-", "65507-"]);
  assert.equal(python(`
done = []
desktop = film.Desktop({}, "before", "ardia", pathlib.Path("."))
desktop.js = lambda body: done.append("down" if ", 1);" in body else "up")
desktop.wait = lambda seconds: done.append(seconds)
desktop.hold("w", "2")
print(done)`), "['down', 2.0, 'up']");
});

test("a size GNOME ignores while a window is still opening is asked for again", (t) => {
  const { said, sent } = gnome(t, [["place", "ardia 10,20 800x500"], ["click", "ardia:1,1"]], [ARDIA]);
  assert.deepEqual(said, [null, null]);
  assert.equal(sent.match(/move_resize_frame\(true, 10, 20, 800, 500\)/g).length, 3);
  assert.match(sent, /notify_absolute_motion\(now, 11, 21\)/);
});

test("a check that doesn't hold fails its step and names what it waited for", (t) => {
  const { said } = gnome(t, [["expect", "ardia"], ["expect", "editor"], ["absent", "settings"], ["absent", "ardia"], ["place", "editor 0,40 340x300"], ["click", "settings:1,1"]], [ARDIA, EDITOR]);
  assert.equal(said[0], null);
  assert.match(said[1], /editor getting the focus took over 5 s/);
  assert.equal(said[2], null);
  assert.match(said[3], /ardia going away took over 5 s/);
  assert.match(said[4], /editor is \[380, 340\], not \[340, 300\]; it may not go that small/);
  assert.match(said[5], /there is no settings window/);
});

test("an error inside GNOME Shell is never taken for success", (t) => {
  const dir = scratch(t);
  writeFileSync(join(dir, "gdbus"), `#!/bin/sh\necho "(false, 'TypeError: w is undefined')"\n`);
  chmodSync(join(dir, "gdbus"), 0o755);
  assert.match(python(`
import os
try:
    film.Desktop(dict(os.environ), "after", "ardia", None).step("move", "1,1")
except film.Problem as problem:
    print(problem)`, { env: { PATH: `${dir}:${process.env.PATH}` } }), /GNOME Shell couldn't do that: TypeError: w is undefined/);
});

test("filming waits until GNOME has started and its overview is closed", () => {
  const source = python(`import inspect\nprint(inspect.getsource(film.film))`);
  const [started, closed, filmed] = ["until(desktop.ready, 60", "until(desktop.ready, 10", "recorder.mark()"].map((part) => source.indexOf(part));
  assert.ok(0 < started && started < source.indexOf('start("editor"') && source.indexOf('start("ardia"') < closed && closed < filmed);
  const shell = python(`
desktop = film.Desktop({}, "after", "ardia", None)
desktop.js = lambda body: body
print(desktop.ready())`);
  const ready = (layoutManager, overview) => new Function("Main", shell)({ layoutManager, overview });
  const overview = { visible: true, hide() { this.asked = true; } };
  assert.equal(ready({ _startingUp: true }, overview), false);
  assert.equal(overview.asked, undefined, "GNOME opens the overview again when it finishes starting");
  assert.equal(ready({ _startingUp: false }, overview), false);
  assert.equal(overview.asked, true);
  assert.equal(ready({ _startingUp: false }, { visible: false }), true);
});

test("each step starts at the same moment on both sides, and a side that stopped early holds its last picture", () => {
  const { before, after } = JSON.parse(python(`print(json.dumps(film.in_step({
    "before": ([["b0", 9.5], ["b1", 10.5], ["b2", 11.25], ["b3", 14.0]], [10.0, 11.0, 14.5]),
    "after": ([["a0", 99.0], ["a1", 100.25], ["a2", 103.5]], [100.0, 103.0, 104.0, 106.0]),
})))`));
  assert.deepEqual(before, [["b0", 0.5], ["b1", 2.5], ["b1", 0.25], ["b2", 2.75], ["b3", 0.5], ["b3", 2]]);
  assert.deepEqual(after, [["a0", 0.25], ["a1", 2.75], ["a1", 0.5], ["a2", 3], ["a2", 2]]);
  const length = (frames) => frames.reduce((sum, [, seconds]) => sum + seconds, 0);
  assert.equal(length(before), length(after));
});

test("a film opens on the last picture before its first step, and a side that never got there shows where it stopped", () => {
  const { before, after } = JSON.parse(python(`print(json.dumps(film.in_step({
    "before": ([["empty", 1.0], ["stuck", 60.0]], [61.0]),
    "after": ([["empty", 1.0], ["opened", 9.0], ["a1", 11.0]], [10.0, 13.0]),
})))`));
  assert.deepEqual(before, [["stuck", 3]]);
  assert.deepEqual(after, [["opened", 1], ["a1", 2]]);
  assert.deepEqual(JSON.parse(python(`print(json.dumps(film.in_step({"before": ([["b", 1.0]], [2.0]), "after": ([["a", 1.0]], [2.0])})))`)), { before: [["b", 1]], after: [["a", 1]] });
});

test("a window that closes between two looks fails its step instead of ending the whole run", (t) => {
  for (const step of [["place", "ardia 10,20 800x500"], ["focus", "ardia"], ["click", "ardia:1,1"]]) {
    const said = python(`
film.time.sleep = lambda seconds: None
clock = iter(range(10**6))
film.time.monotonic = lambda: next(clock)
desktop = film.Desktop({}, "before", "ardia", pathlib.Path(${JSON.stringify(scratch(t))}))
desktop.js = lambda body: None
desktop.change = lambda name, code: None
desktop.window = lambda name: None
for look in (lambda: desktop.step(*${JSON.stringify(step)}), lambda: desktop.drawn("ardia")):
    try:
        look()
        print("passed")
    except film.Problem as problem:
        print(problem)`);
    assert.match(said, /^.*there is no ardia window.*\n.*there is no ardia window.*$/, step[0]);
  }
});

function filmed(t, { steps = [["wait", "1"]], opens = true, exit = null, exitsAt = null, second = {} } = {}) {
  const dir = scratch(t);
  return JSON.parse(python(`
import types
film.OUT = pathlib.Path(${JSON.stringify(dir)})
steps, opens, exit_code, exits_at, second = json.loads(sys.stdin.read())
now, code = [0.0], [None]
def sleep(seconds): now[0] += seconds
film.time.sleep, film.time.monotonic = sleep, lambda: now[0]
film.subprocess.run = lambda *command, **options: None
killed = []
film.os.killpg = lambda pid, way: killed.append(pid)
class Process:
    pid, returncode = 0, None
    def __init__(self, command, **options): self.app = "--no-onboarding" in command
    def poll(self):
        self.returncode = code[0] if self.app else None
        return self.returncode
    def wait(self, seconds): return 0
film.subprocess.Popen = Process
done = []
class Second:
    pid, returncode = 2, None
    def poll(self):
        self.returncode = second["exit"] if len(done) - 1 >= second.get("exitsAt", 99) else None
        return self.returncode
    def wait(self, seconds): return 0
class Desktop:
    launched = None
    def __init__(self, *rest): pass
    def ready(self): return True
    def js(self, body): return None
    def place(self, *rest): pass
    def focus(self, name): pass
    def settle(self): pass
    def window(self, name): return opens
    def drawn(self, name): return opens
    def step(self, verb, value):
        done.append(verb)
        if verb == "open": self.launched = Second()
        if len(done) - 1 == exits_at: code[0] = exit_code
class Recorder:
    def __init__(self, *rest): self.frames, self.marks = 0, []
    def start(self): pass
    @property
    def taken(self):
        self.frames += 1
        return [["frame", at] for at in range(self.frames)]
    def mark(self): self.marks.append(now[0])
    def finish(self): self.mark()
film.Desktop, film.Recorder = Desktop, Recorder
problems, take = film.film("before", "ardia", {}, steps, pathlib.Path(${JSON.stringify(dir)}))
print(json.dumps({"problems": problems, "recorded": bool(take), "steps": done, "cleaned": 2 in killed}))`, { input: JSON.stringify([steps, opens, exit, exitsAt, second]) }).split("\n").at(-1));
}

test("a side whose app never opens still brings back a recording and says why", (t) => {
  const { problems, recorded, steps } = filmed(t, { opens: false });
  assert.equal(problems.length, 1);
  assert.match(problems[0], /starting Ardia took over 60 s/);
  assert.equal(recorded, true);
  assert.deepEqual(steps, []);
});

test("Ardia may quit after its window is closed on purpose, but not badly and not before", (t) => {
  const steps = [["close", "ardia"], ["wait", "1"], ["shot", "end"]];
  for (const exitsAt of [0, 1]) assert.deepEqual(filmed(t, { steps, exit: 0, exitsAt }), { problems: [], recorded: true, steps: ["close", "wait", "shot"], cleaned: false });
  assert.deepEqual(filmed(t, { steps, exit: -11, exitsAt: 1 }).problems, ["Ardia quit badly (exit code -11) at wait 1"]);
  const early = filmed(t, { steps: [["wait", "1"], ["close", "ardia"]], exit: 0, exitsAt: 0 });
  assert.deepEqual([early.problems, early.steps], [["Ardia closed by itself (exit code 0) at wait 1"], ["wait"]]);
  assert.deepEqual(filmed(t, { steps: [["close", "settings"]], exit: 0, exitsAt: 0 }).problems, ["Ardia closed by itself (exit code 0) at close settings"]);
});

test("an Ardia that a link starts after the first one quit is watched in its place", (t) => {
  const steps = [["close", "ardia"], ["open", "https://example.com"], ["wait", "1"], ["shot", "end"]];
  const quit = { steps, exit: 0, exitsAt: 0 };
  assert.deepEqual(filmed(t, quit), { problems: [], recorded: true, steps: ["close", "open", "wait", "shot"], cleaned: true });
  assert.deepEqual(filmed(t, { ...quit, second: { exit: -11, exitsAt: 2 } }).problems, ["Ardia closed by itself (exit code -11) at wait 1"]);
  assert.deepEqual(filmed(t, { ...quit, second: { exit: 0, exitsAt: 1 } }).problems, ["Ardia closed by itself (exit code 0) at open https://example.com"]);
  const quitsLate = { steps, exit: 0, exitsAt: 2 };
  assert.deepEqual(filmed(t, { ...quitsLate, second: { exit: 0, exitsAt: 1 } }).problems, [], "it only passed the link on");
  assert.deepEqual(filmed(t, { ...quitsLate, second: { exit: 1, exitsAt: 3 } }).problems, ["Ardia closed by itself (exit code 1) at shot end"]);
  const forwards = { steps: [["open", "https://example.com"], ["wait", "1"]], second: { exit: 0, exitsAt: 0 } };
  assert.deepEqual(filmed(t, forwards).problems, []);
  assert.deepEqual(filmed(t, { ...forwards, exit: -6, exitsAt: 1 }).problems, ["Ardia closed by itself (exit code -6) at wait 1"]);
});

test("a step waits until the picture stops changing, and never past its deadline", (t) => {
  const dir = scratch(t);
  const pictures = (changing) => Number(python(`
desktop = film.Desktop({}, "after", "ardia", pathlib.Path(${JSON.stringify(dir)}))
now, taken = [0.0], []
film.time.monotonic = lambda: now[0]
def picture(path):
    now[0] += 0.125
    taken.append(1)
    path.write_text(str(min(len(taken), ${changing})))
desktop.picture = picture
desktop.settle()
print(len(taken))`));
  assert.equal(pictures(1), 4);
  assert.equal(pictures(7), 10);
  assert.equal(pictures(10_000), 40);
});

test("the runner's half refuses any machine but the one scripts/agent/run starts", (t) => {
  const dir = scratch(t);
  for (const env of [{ GITHUB_ACTIONS: "" }, { GITHUB_ACTIONS: "true" }]) {
    const { AGENT_DOWNLOADS: _downloads, ...elsewhere } = process.env;
    const ran = spawnSync("python3", ["-I", script, "--on-runner", "--before", "a:1", "--after", "b:2", "--steps", Buffer.from("wait 1").toString("base64")], { encoding: "utf8", env: { ...elsewhere, ...env, RUNNER_TEMP: dir } });
    assert.equal(ran.status, 2);
    assert.match(ran.stderr, /only runs on the CI machine/);
  }
});

function github(t, runs) {
  const dir = scratch(t);
  const root = join(dir, "clone");
  mkdirSync(root);
  const git = (...args) => {
    const done = spawnSync("git", ["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null", ...args], { cwd: root, encoding: "utf8" });
    assert.equal(done.status, 0, done.stderr);
    return done.stdout.trim();
  };
  git("init", "-q", "-b", "main");
  const commit = (name) => (git("commit", "-q", "--allow-empty", "-m", name), git("rev-parse", "HEAD"));
  const [old, fork] = [commit("old"), commit("fork")];
  const later = commit("later");
  git("update-ref", "refs/remotes/origin/main", later);
  git("checkout", "-q", "-b", "change", fork);
  const change = commit("change");
  const shas = { old, fork, later, change };
  const table = runs.map(([name, branch, kept], index) => ({ id: index + 1, sha: shas[name], branch, kept }));
  writeFileSync(join(dir, "gh"), `#!/usr/bin/env python3
import json, re, sys
runs = json.loads(${JSON.stringify(JSON.stringify(table))})
path = sys.argv[2]
run = re.search(r"runs/(\\d+)/artifacts", path)
if run:
    one = next(one for one in runs if one["id"] == int(run[1]))
    print(json.dumps({"artifacts": [{"expired": not one["kept"]}]}))
else:
    sha, branch = re.search(r"head_sha=(\\w+)", path), re.search(r"branch=(\\w+)", path)
    print(json.dumps({"workflow_runs": [{"id": one["id"], "head_sha": one["sha"]} for one in runs if (sha and one["sha"] == sha[1]) or (branch and one["branch"] == branch[1])]}))
`);
  chmodSync(join(dir, "gh"), 0o755);
  const picked = python(`
film.ROOT = pathlib.Path(${JSON.stringify(root)})
try:
    print(json.dumps([one["run"] for one in film.pick(${JSON.stringify(change)}, None)]))
except film.Problem as problem:
    print(json.dumps(str(problem)))`, { env: { PATH: `${dir}:${process.env.PATH}` } });
  return JSON.parse(picked);
}

test("the before side is the newest kept main build at or before the branch's fork", (t) => {
  assert.deepEqual(github(t, [["later", "main", true], ["fork", "main", false], ["old", "main", true], ["change", "change", true]]), [3, 4]);
  assert.deepEqual(github(t, [["later", "main", true], ["old", "main", false], ["change", "change", true]]), [1, 3]);
  assert.match(github(t, [["later", "main", true], ["change", "change", false]]), /kept for one day.*scripts\/agent\/start-workflow linux\.yml .* -f cpu=x64 -f build=app /);
  assert.match(github(t, [["fork", "main", false], ["change", "change", true]]), /no recent main build/);
});

test("a command that hangs is stopped and named", () => {
  const said = python("try:\n    film.output('sleep', '600', limit=1)\nexcept film.Problem as problem:\n    print(problem)");
  assert.match(said, /^sleep 600 failed: .*still running after 1 s[^]*stopped sleep and everything it started at the 1 s deadline$/);
});
