import assert from "node:assert/strict";
import { execFile as execFileCallback, spawn } from "node:child_process";
import { once } from "node:events";
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import { endGroup } from "../lib/end-group.mjs";
import { isAlive } from "../lib/pid.mjs";

const execFile = promisify(execFileCallback);
const root = fileURLToPath(new URL("../..", import.meta.url));
const skip = process.platform === "win32";

function isRunning(pid) {
  if (process.platform !== "linux") return isAlive(Number(pid));
  try {
    return !/\) Z/.test(readFileSync(`/proc/${pid}/stat`, "utf8"));
  } catch (error) {
    if (error.code === "ENOENT" || error.code === "ESRCH") return false;
    throw error;
  }
}

const RUNNER = `
import importlib.machinery, importlib.util, os, pathlib, signal, subprocess, sys, tempfile, threading, time
root, tmp, busy_when, wakes = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2]), int(sys.argv[3]), sys.argv[4] == "wakes"
stop = signal.Signals[sys.argv[5]]
sys.dont_write_bytecode = True
sys.path.insert(0, str(root / "scripts/linux"))
import interruptible

busy = tmp / "busy"
busy.mkdir()
scratch = tmp / "scratch"
scratch.mkdir()


def load(path):
    path = root / path
    sys.path.insert(0, str(path.parent))
    loader = importlib.machinery.SourceFileLoader("script", str(path))
    module = importlib.util.module_from_spec(importlib.util.spec_from_loader("script", loader))
    sys.modules["script"] = module
    loader.exec_module(module)
    return module


def child(*_, half=None, **__):
    if half:
        half.parent.mkdir(parents=True, exist_ok=True)
    subprocess.run(["sh", "-c", '[ -z "$2" ] || echo half > "$2"; echo $$ > "$1/$$"; [ -n "$2" ] || exec sleep 40; while :; do echo half > "$2"; sleep 0.002; done 2>/dev/null', "sh", str(busy), str(half or "")], check=True)


def builder(*_, **options):
    with tempfile.TemporaryDirectory(dir=scratch):
        try:
            child(**options)
        finally:
            time.sleep(0.6)


def stubborn(also):
    subprocess.run(["sh", "-c", f'trap "" TERM {also}; echo $$ > "$1/$$"; while :; do sleep 0.1; done', "sh", str(busy)])


def slow(*_, **__):
    (busy / f"job-{threading.get_ident()}").touch()
    time.sleep(40)


def interrupt():
    while len(list(busy.iterdir())) < busy_when:
        time.sleep(0.01)
    time.sleep(0.3)
    os.kill(os.getpid(), stop) if wakes else signal.raise_signal(stop)


signal.signal(signal.SIGINT, signal.default_int_handler)
threading.Thread(target=interrupt, daemon=True).start()
`;

async function interrupted(t, body, { jobs = 1, wakes = false, stop = "SIGINT", prepare = () => {} } = {}) {
  const tmp = mkdtempSync(join(tmpdir(), "interruptible-"));
  prepare(tmp);
  const script = join(tmp, "case.py");
  writeFileSync(script, `${RUNNER}\ndef case():\n${body.trim().split("\n").map((line) => `    ${line}`).join("\n")}\n\n\ninterruptible.run(case)\nprint("not interrupted")\n`);
  const run = spawn("python3", [script, root, tmp, String(jobs), wakes ? "wakes" : "missed", stop], { env: { ...process.env, PATH: `${join(tmp, "bin")}:${process.env.PATH}` }, detached: true, stdio: ["ignore", "pipe", "pipe"] });
  t.after(async () => {
    await endGroup(run);
    rmSync(tmp, { recursive: true, force: true });
  });
  let output = "";
  for (const stream of [run.stdout, run.stderr]) stream.on("data", (data) => { output += data; });
  const late = setTimeout(() => { output += "\nstill running after 20 s"; endGroup(run); }, 20_000);
  const closed = once(run, "close");
  const [, signal] = await once(run, "exit");
  clearTimeout(late);
  const alive = readdirSync(join(tmp, "busy")).filter((name) => /^\d+$/.test(name) && isRunning(name));
  await endGroup(run);
  await closed;
  assert.equal(signal, stop, output);
  assert.deepEqual(alive, [], `children left running: ${output}`);
  assert.deepEqual(readdirSync(join(tmp, "scratch")), [], `left behind: ${output}`);
  return { tmp, output };
}

const program = (tmp, name, body) => {
  mkdirSync(join(tmp, "bin"), { recursive: true });
  writeFileSync(join(tmp, "bin", name), `#!/bin/sh\n${body}\n`, { mode: 0o755 });
};
const slowXz = (tmp) => program(tmp, "xz", `echo half; echo $$ > "${tmp}/busy/$$"; exec sleep 40`);

const STAGED = `
script = load("scripts/linux/package.py")
staged = tmp / "staged"
(staged / "lib/ardia").mkdir(parents=True)
(staged / "lib/ardia/VERSION").write_text("1.0.0\\n")
script.linux_formats.build_deb = lambda root, path, *_: builder(half=path)
script.linux_formats.build_appimage = lambda root, path, *_: path.write_text("whole")
script.linux_formats.export_flatpak_repo_from_dir = lambda root, path, *_, **__: builder(half=path / "objects")
out = tmp / "out"
`;

for (const stop of ["SIGINT", "SIGTERM"])
  test(`${stop} while packages are built stops the builders and leaves only finished packages`, { skip }, async (t) => {
    const { tmp } = await interrupted(t, `${STAGED}
script.pack_staged(staged, out / "a.tar.xz", "1.0.0", deb=out / "a.deb", appimage=out / "a.AppImage", flatpak_repo=out / "repo")`, { jobs: 3, stop, prepare: slowXz });
    assert.deepEqual(readdirSync(join(tmp, "out")), ["a.AppImage"]);
  });

test("Ctrl-C the moment a package is marked ready keeps the package", { skip }, async (t) => {
  const { tmp } = await interrupted(t, `${STAGED}
class Ready:
    def __truediv__(self, name):
        return self
    def touch(self):
        raise KeyboardInterrupt
script.pack_staged(staged, version="1.0.0", appimage=out / "a.AppImage", ready_dir=Ready())`);
  assert.deepEqual(readdirSync(join(tmp, "out")), ["a.AppImage"]);
});

test("Ctrl-C while the only package is built stops it and leaves nothing", { skip }, async (t) => {
  const { tmp } = await interrupted(t, `${STAGED}
script.pack_staged(staged, version="1.0.0", deb=out / "a.deb")`, { wakes: true });
  assert.deepEqual(readdirSync(join(tmp, "out")), []);
});

const WORK_IN_PYTHON = {
  "audit.py waits for gh": `
script = load(".agents/skills/optimize-ci/scripts/audit.py")
script.gh_api = child
script.daily_run_counts(1)`,
  "audit.py asks GitHub": `
script = load(".agents/skills/optimize-ci/scripts/audit.py")
script.gh_api = slow
script.daily_run_counts(1)`,
  "a builder ignores the first signal": `
interruptible.STOP_SECONDS = 2
interruptible.at_once(stubborn, [""], 1)`,
  "a second Ctrl-C comes while it stops": `
interruptible.STOP_SECONDS = 2
def again():
    time.sleep(0.9)
    os.kill(os.getpid(), signal.SIGINT)
threading.Thread(target=again, daemon=True).start()
interruptible.at_once(stubborn, ["INT"], 1)`,
  "a builder leaves a child behind that ignores the first signal": `
interruptible.STOP_SECONDS = 2
(tmp / "stays").write_text('trap "" TERM; echo $$ > "$1/$$"; while :; do sleep 0.1; done')
interruptible.at_once(lambda _: subprocess.run(["sh", "-c", 'sh "$1" "$2" & wait', "sh", str(tmp / "stays"), str(busy)]), [1], 1)`,
  "jobs are still being submitted and haven't started their builders": `
submit = interruptible.concurrent.futures.ThreadPoolExecutor.submit
def interrupted(*job):
    submit(*job)
    while not list(busy.iterdir()):
        time.sleep(0.01)
    raise KeyboardInterrupt
def job(_):
    with tempfile.TemporaryDirectory(dir=scratch):
        (busy / "job").touch()
        time.sleep(0.8)
        try:
            builder()
        except subprocess.CalledProcessError:
            builder(half=scratch / "package")
interruptible.concurrent.futures.ThreadPoolExecutor.submit = interrupted
try:
    interruptible.at_once(job, [1, 2], 2)
except KeyboardInterrupt:
    interruptible.stop_all(jobs=True)
    (scratch / "package").unlink(missing_ok=True)
    raise`,
  "one job failed and another still runs": `
started = threading.Event()
def job(fails):
    if fails:
        started.wait()
        raise ValueError("a job failed")
    started.set()
    child()
interruptible.at_once(job, [True, False], 2)`,
};

for (const [name, body] of Object.entries(WORK_IN_PYTHON))
  test(`Ctrl-C ends the script while ${name}`, { skip }, async (t) => {
    await interrupted(t, body);
  });

const STAYS = 'trap "" TERM; echo $$ > "$1/$$"; while :; do sleep 0.1; done';
const ORPHANS = {
  "whose builder Python killed first": `
subprocess.run(["sh", "-c", 'sh "$1" "$2" & wait', "sh", str(tmp / "stays"), str(busy)])`,
  "that a builder started after it was told to stop": `
builder = """trap 'sh "$1" "$2" & exit' TERM; echo $$ > "$2/$$"; while :; do sleep 0.05; done"""
interruptible.at_once(lambda _: subprocess.run(["sh", "-c", builder, "sh", str(tmp / "stays"), str(busy)]), [1], 1)`,
  "whose builder ended just before it could be stopped": `
listing, ended = interruptible.processes, threading.Event()
def processes():
    listed = listing()
    (tmp / "end").touch()
    ended.wait()
    return listed
interruptible.processes = processes
def job(_):
    subprocess.run(["sh", "-c", 'echo $$ > "$2/$$"; while [ ! -e "$3" ]; do sleep 0.05; done; sh "$1" "$2" & exit', "sh", str(tmp / "stays"), str(busy), str(tmp / "end")])
    while len(list(busy.iterdir())) < 2:
        time.sleep(0.01)
    ended.set()
interruptible.at_once(job, [1], 1)`,
};

for (const [name, body] of Object.entries(ORPHANS))
  test(`a SIGINT sent only to Python stops a child ${name}`, { skip: process.platform !== "linux" }, async (t) => {
    await interrupted(t, `interruptible.STOP_SECONDS = 2\n(tmp / "stays").write_text('${STAYS}')\n${body.trim()}`, { wakes: true });
  });

for (const stop of ["SIGINT", "SIGTERM"])
  test(`a ${stop} sent only to linux_formats.py stops what its builder started`, { skip: process.platform !== "linux" }, async (t) => {
    const tmp = mkdtempSync(join(tmpdir(), "interruptible-"));
    program(tmp, "flatpak", "sleep 40 2>/dev/null & echo $! >&2; wait");
    const run = spawn("python3", ["-I", join(root, "scripts/linux/linux_formats.py"), "bundle-flatpak", "--repo", join(tmp, "repo"), "--destination", join(tmp, "a.flatpak")], { env: { ...process.env, ARDIA_FLATPAK_PARALLEL_XZ: "", PATH: `${join(tmp, "bin")}:${process.env.PATH}` }, detached: true, stdio: ["ignore", "ignore", "pipe"] });
    t.after(async () => {
      await endGroup(run);
      rmSync(tmp, { recursive: true, force: true });
    });
    const exited = once(run, "exit");
    const late = setTimeout(() => endGroup(run), 20_000);
    const { value: child } = await createInterface({ input: run.stderr })[Symbol.asyncIterator]().next();
    run.kill(stop);
    const [, signal] = await exited;
    clearTimeout(late);
    assert.match(child ?? "", /^\d+$/);
    assert.equal(signal, stop);
    assert.equal(isRunning(child), false, `${child} was left running`);
  });

test("a build that can't find what to stop says so once and still ends", { skip: process.platform !== "linux" }, async (t) => {
  const { output } = await interrupted(t, `
import types
interruptible.STOP_SECONDS = 1
interruptible.ctypes.CDLL = lambda *_, **__: types.SimpleNamespace(prctl=lambda *_: -1)
interruptible.adopt_orphans()
os.environ["PATH"] = str(tmp / "nothing")
try:
    interruptible.at_once(lambda _: ((busy / "job").touch(), time.sleep(2)), [1], 1)
except KeyboardInterrupt:
    interruptible.stop_all(jobs=True)
    raise`);
  assert.match(output, /^the kernel won't hand over orphans \(.+\), so .+\nps can't start \(.+\), so .+\n$/);
});

const EVERY_STEP = `
import json, os, pathlib, signal, sys
root, tmp = map(pathlib.Path, sys.argv[1:3])
first, second = (signal.Signals[name] for name in sys.argv[3:])
sys.dont_write_bytecode = True
sys.path.insert(0, str(root / "scripts/linux"))
import interruptible, package

staged, out = tmp / "staged", tmp / "out"
(staged / "lib/ardia").mkdir(parents=True)
(staged / "lib/ardia/VERSION").write_text("1.0.0\\n")
traced = {interruptible.__file__, package.__file__}
builders, steps = {4194000}, 0
signal.signal(signal.SIGINT, signal.default_int_handler)


def interrupted_at(at, told):
    def step(frame, event, _):
        global steps
        if frame.f_code.co_filename not in traced:
            return None
        frame.f_trace_opcodes = True
        if event == "opcode":
            steps += 1
            if steps == at:
                os.write(told, b"2")
                signal.raise_signal(second)
        return step

    def build(root, path, *_):
        path.write_text("half")
        os.write(told, b"1")
        signal.raise_signal(first)

    package.linux_formats.build_deb = build
    interruptible.adopt_orphans = lambda: None
    interruptible.CHECK_SECONDS = 0
    interruptible.processes = lambda: {pid: (os.getpid(), "now") for pid in builders}
    os.kill = lambda pid, _: (builders.discard(pid), os.write(told, b"k"))
    sys._getframe().f_trace_opcodes = True
    sys.settrace(step)
    interruptible.run(lambda: package.pack_staged(staged, version="1.0.0", deb=out / "a.deb"))


at, before, wrong = 0, 0, []
while True:
    at += 1
    reads, told = os.pipe()
    child = os.fork()
    if child == 0:
        os.dup2(os.open(os.devnull, os.O_WRONLY), 2)
        try:
            interrupted_at(at, told)
        finally:
            os._exit(1)
    os.close(told)
    ended = os.waitpid(child, 0)[1]
    seen = os.read(reads, 9).decode()
    os.close(reads)
    started = out.exists()
    left = [path.unlink() for path in out.glob("*")]
    if started:
        out.rmdir()
    if "2" not in seen:
        break
    before += seen.startswith("2")
    came_first = second if seen.startswith("2") else first
    if started and (left or "k" not in seen or not os.WIFSIGNALED(ended) or os.WTERMSIG(ended) != came_first):
        wrong.append(at)
print(json.dumps({"before": before, "after": at - 1 - before, "wrong": wrong}))
`;

const STUCK_OUTPUTS = {
  "nobody reads its output any more": "os.close(reads)",
  "its output is stuck": `
os.set_blocking(writes, False)
try:
    while True:
        os.write(writes, bytes(1024))
except BlockingIOError:
    os.set_blocking(writes, True)`,
};

for (const [name, body] of Object.entries(STUCK_OUTPUTS))
  test(`the signal ends the script even when ${name}`, { skip }, async (t) => {
    const { output } = await interrupted(t, `
interruptible.FLUSH_SECONDS = 1
reads, writes = os.pipe()
${body.trim()}
os.dup2(writes, 1)
print("unsent")
builder()`, { stop: "SIGTERM", wakes: true });
    assert.equal(output, "");
  });

const STUCK_ERRORS = {
  "prints what its builder said and nobody reads its errors any more": ["nobody reads its output any more", "unsent"],
  "prints what its builder said and its errors are stuck": ["its output is stuck", "unsent"],
  "waits to print its builder's progress": ["its output is stuck", "PROGRESS"],
};

for (const [name, [stuck, line]] of Object.entries(STUCK_ERRORS))
  test(`the signal ends the script even when it ${name}`, { skip: process.platform !== "linux" }, async (t) => {
    await interrupted(t, `
script = load("scripts/linux/linux_formats.py")
script.FLATPAK_BUILDER_PROGRESS = __import__("re").compile("PROGRESS")
interruptible.FLUSH_SECONDS = 1
reads, writes = os.pipe()
${STUCK_OUTPUTS[stuck].trim()}
os.dup2(writes, 2)
script.run_flatpak_builder(["sh", "-c", 'echo ${line}; echo $$ > "$1/$$"; exec sleep 40', "sh", str(busy)])`, { stop: "SIGTERM", wakes: true });
  });

test("the signal ends the script even when it can't say that it found nothing to stop", { skip }, async (t) => {
  await interrupted(t, `
interruptible.FLUSH_SECONDS = 1
reads, writes = os.pipe()
${STUCK_OUTPUTS["its output is stuck"].trim()}
os.dup2(writes, 2)
os.environ["PATH"] = str(tmp / "nothing")
(busy / "job").touch()
time.sleep(40)`, { stop: "SIGTERM", wakes: true });
});

test("a short command waits for a slow reader of its warning and then ends well", { skip: process.platform !== "linux" }, async (t) => {
  const tmp = mkdtempSync(join(tmpdir(), "interruptible-"));
  t.after(() => rmSync(tmp, { recursive: true, force: true }));
  const [script, full, read, worked, status] = ["short.py", "full", "read", "worked", "status"].map((name) => join(tmp, name));
  writeFileSync(script, `
import os, pathlib, sys, types
sys.dont_write_bytecode = True
sys.path.insert(0, sys.argv[1])
import interruptible
interruptible.FLUSH_SECONDS = 0.2
interruptible.ctypes.CDLL = lambda *_, **__: types.SimpleNamespace(prctl=lambda *_: -1)
writes = 2
${STUCK_OUTPUTS["its output is stuck"].trim()}
pathlib.Path(sys.argv[2]).touch()
read, worked = map(pathlib.Path, sys.argv[3:])
interruptible.run(lambda: worked.write_text("after" if read.exists() else "before"))
`);
  const { stdout } = await execFile("sh", ["-c", '{ python3 "$1" "$2" "$3" "$4" "$5"; echo $? > "$6"; } 2>&1 >/dev/null | { while [ ! -e "$3" ]; do sleep 0.05; done; sleep 2; touch "$4"; cat; }', "sh", script, join(root, "scripts/linux"), full, read, worked, status], { maxBuffer: 2 ** 24, timeout: 20_000 });
  assert.match(stdout.replaceAll("\0", ""), /^the kernel won't hand over orphans \(.+\), so .+\n$/);
  assert.equal(readFileSync(worked, "utf8"), "after", "it goes on only once the warning is read");
  assert.equal(readFileSync(status, "utf8"), "0\n");
});

for (const [error, said] of [['SystemExit("bad argument")', /^bad argument\nexiting\n$/], ['ValueError("bad value")', /ValueError: bad value\nexiting\n$/]])
  test(`a SIGTERM while the script exits with a ${error.split("(")[0]} ends it as it would any other`, { skip }, async (t) => {
    const { output } = await interrupted(t, `
import atexit
atexit.register(lambda: (print("exiting", file=sys.stderr, flush=True), signal.raise_signal(signal.SIGTERM)))
raise ${error}`, { stop: "SIGTERM" });
    assert.match(output, said);
  });

test("a SIGTERM after the work is done ends the script as it would any other", { skip }, async (t) => {
  const { output } = await interrupted(t, `
import atexit
atexit.register(lambda: (print("exiting", flush=True), signal.raise_signal(signal.SIGTERM)))`, { stop: "SIGTERM" });
  assert.equal(output, "not interrupted\nexiting\n");
});

test("a second signal at any step before or after the first leaves nothing behind", { skip }, async (t) => {
  const pairs = [["SIGINT", "SIGINT"], ["SIGINT", "SIGTERM"], ["SIGTERM", "SIGINT"], ["SIGTERM", "SIGTERM"]];
  await Promise.all(pairs.map(async ([first, second]) => {
    const tmp = mkdtempSync(join(tmpdir(), "interruptible-"));
    t.after(() => rmSync(tmp, { recursive: true, force: true }));
    const script = join(tmp, "every_step.py");
    writeFileSync(script, EVERY_STEP);
    const { stdout } = await execFile("python3", [script, root, tmp, first, second], { timeout: 100_000 });
    const { before, after, wrong } = JSON.parse(stdout);
    t.diagnostic(`${first} then ${second}: ${before} steps before, ${after} after, wrong at ${JSON.stringify(wrong)}`);
    assert.ok(before > 50 && after > 50, stdout);
    assert.deepEqual(wrong, [], `${first} then ${second}`);
  }));
});

test("Ctrl-C starts no job that was still queued", { skip }, async (t) => {
  const { tmp } = await interrupted(t, "interruptible.at_once(child, range(40), 4)", { jobs: 4 });
  assert.equal(readdirSync(join(tmp, "busy")).length, 4);
});

test("jobs keep their order, and a failure is passed on once running jobs are done and drops the queued ones", { skip }, async (t) => {
  const { output } = await interrupted(t, `
ran, started = [], threading.Event()
def work(n):
    if n == 3:
        started.wait()
    if n == 4:
        started.set()
    time.sleep(0.02 * (3 - n % 3))
    ran.append(n)
    if n == 3:
        raise TimeoutError("three")
    return n
print(interruptible.at_once(work, [0, 1, 2], 3))
try:
    interruptible.at_once(work, range(3, 60), 2)
except TimeoutError as error:
    print("raised", error, 4 in ran, len(ran) < 60)
interruptible.at_once(slow, [1], 1)`);
  assert.equal(output, "[0, 1, 2]\nraised three True True\n");
});
