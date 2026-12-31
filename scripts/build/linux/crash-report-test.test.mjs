import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { once } from "node:events";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { describe, test } from "node:test";
import { fileURLToPath } from "node:url";

const script = fileURLToPath(new URL("./crash-report-test.sh", import.meta.url));
const linux = process.platform === "linux"
  && spawnSync("sudo", ["-n", "unshare", "--net", "python3", "-c", "import socket, sys; sys.exit(0 if [n for _, n in socket.if_nameindex()] == ['lo'] else 1)"]).status === 0;
if (process.env.ARDIA_REQUIRE_CRASH_FIXTURES === "1") {
  assert.ok(linux, "Crash-report fixtures require a loopback-only network namespace");
}

const FAKE = String.raw`#!/usr/bin/env python3
import glob, json, os, signal, socket, subprocess, sys, threading, time, urllib.request, uuid
bug = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "bug")).read()
data = os.environ["ARDIA_DATA_DIR"]
if bug.startswith("plants-a-link ") and not os.path.lexists(os.environ["HOME"] + "/b"):
    os.symlink(bug.split()[1], os.environ["HOME"] + "/b")
dumps = data + "/Chromium/Ardia Crash Reports"
os.makedirs(dumps, exist_ok=True)
page = "--type=renderer" in sys.argv
def crash(number, _):
    if bug == "reports-at-once":
        send("$exception", source="native_crash")
    if bug != "no-dump":
        open(f"{dumps}/{'renderer' if page else 'browser'}-{signal.Signals(number).name}-{uuid.uuid4()}.dmp", "w").close()
    signal.signal(number, signal.SIG_DFL)
    os.kill(os.getpid(), number)
for number in (signal.SIGSEGV, signal.SIGABRT, signal.SIGTRAP):
    signal.signal(number, crash)
signal.signal(signal.SIGTERM, lambda *_: (bug in ("dump-on-quit", "breaks-after-a-quit") and open(f"{dumps}/browser-SIGTERM-quit.dmp", "w").close(), os._exit(0)))
def fork_without_exec(wanted):
    browser = os.getpid()
    while wanted:
        child = os.fork()
        a_set_lists_it_early = (child or os.getpid()) % 256 < 64
        if child and a_set_lists_it_early:
            wanted -= 1
        elif child:
            os.waitpid(child, 0)
        else:
            for number in (signal.SIGSEGV, signal.SIGABRT, signal.SIGTRAP, signal.SIGTERM):
                signal.signal(number, signal.SIG_DFL)
            while a_set_lists_it_early and os.getppid() == browser:
                time.sleep(0.1)
            os._exit(0)
if bug == "forks-without-exec" and not page:
    fork_without_exec(64)
def pause():
    while True:
        time.sleep(0.2)
if page:
    urllib.request.urlopen(sys.argv[2] + "/shown").read()
    pause()
state = json.load(open(data + "/telemetry.json"))
broken = bug == "breaks-after-a-quit" and glob.glob(dumps + "/*-quit.dmp")
gone = "--type=gone" in sys.argv
def send(event, **more):
    if state["sharing"] or bug == "sends-when-off" or event == "daily_active":
        attributes = [{"key": k, "value": {"stringValue": v}} for k, v in {"event": event, "uuid": str(uuid.uuid4()), **more}.items() if v]
        text = "SIGSEGV at 0x1234" if bug == "writes-beside-the-daily-count" and event == "daily_active" else event
        body = {"resourceLogs": [{"scopeLogs": [{"scope": {"name": "ardia.analytics"}, "logRecords": [{"body": {"stringValue": text}, "attributes": attributes}]}]}]}
        urllib.request.urlopen(urllib.request.Request(os.environ["ARDIA_TEST_TELEMETRY_ENDPOINT"], json.dumps(body).encode()))
def announce():
    send("app_launched")
    os.makedirs(data + "/Telemetry/local", exist_ok=True)
    with open(data + "/Telemetry/local/today.jsonl", "a") as log:
        log.write(json.dumps({"at": 1, "sent": state["sharing"], "event": "app_launched"}, separators=(",", ":")) + "\n")
if gone:
    announce()
    os._exit(1)
pages = []
def devtools(server):
    while True:
        client = server.accept()[0]
        path = client.recv(4096).split()[1].decode()
        if path == "/json/list":
            body = json.dumps([{"type": "page", "url": url, "webSocketDebuggerUrl": f"ws://127.0.0.1/devtools/page/{number}"} for number, (url, _) in enumerate(pages)]).encode()
            client.sendall(b"HTTP/1.1 200 OK\r\nContent-Length: %d\r\nConnection: close\r\n\r\n" % len(body) + body)
        else:
            client.sendall(b"HTTP/1.1 101 Switching Protocols\r\n\r\n")
            if b"Page.crash" in client.recv(4096):
                child = pages[int(path.split("/")[-1])][1]
                child.send_signal(signal.SIGTRAP)
                child.wait()
        client.close()
for argument in sys.argv:
    if argument.startswith("--remote-debugging-port="):
        threading.Thread(target=devtools, args=(socket.create_server(("127.0.0.1", int(argument.split("=")[1]))),), daemon=True).start()
def control(server):
    while True:
        client = server.accept()[0]
        for line in client.makefile():
            asked = json.loads(line)
            if asked["method"] == "new_tab":
                urllib.request.urlopen(asked["params"]["url"]).read()
                pages.append((asked["params"]["url"], subprocess.Popen([sys.executable, os.path.abspath(__file__), "--type=renderer", asked["params"]["url"]])))
            result = {"windows": [{"category": "main", "first_frame_drawn": True}]} if asked["method"] == "debug.windows" else {}
            client.sendall((json.dumps({"id": asked["id"], "result": result}) + "\n").encode())
if os.path.exists(data + "/ArdiaControl.sock"):
    os.unlink(data + "/ArdiaControl.sock")
server = socket.socket(socket.AF_UNIX)
server.bind(data + "/ArdiaControl.sock")
server.listen()
threading.Thread(target=control, args=(server,), daemon=True).start()
if bug != "forgets-the-daily-count":
    once = "" if bug == "gives-the-daily-count-no-id" else str(uuid.uuid4())
    about = {"crash_signal": "SIGSEGV"} if bug == "tells-of-the-crash-in-the-daily-count" else {}
    send("daily_active", uuid=once, distinct_id=state["installId"] if bug == "names-the-install-in-the-daily-count" else str(uuid.uuid4()) if bug == "gives-the-daily-count-another-id" else once, **about)
if bug == "sends-something-unreadable":
    urllib.request.urlopen(urllib.request.Request(os.environ["ARDIA_TEST_TELEMETRY_ENDPOINT"], b"\x1f\x8bnot json"))
if bug == "uploads-elsewhere":
    urllib.request.urlopen(urllib.request.Request(os.environ["ARDIA_TEST_TELEMETRY_ENDPOINT"].replace("/otel/v1/logs", "/upload"), b"{}"))
if bug == "sends-an-empty-envelope":
    urllib.request.urlopen(urllib.request.Request(os.environ["ARDIA_TEST_TELEMETRY_ENDPOINT"], b'{"event": "app_launched"}'))
if bug == "asks-in-another-way":
    try:
        urllib.request.urlopen(urllib.request.Request(os.environ["ARDIA_TEST_TELEMETRY_ENDPOINT"], method="HEAD"))
    except OSError:
        pass
if bug == "says-a-wrong-length":
    address = os.environ["ARDIA_TEST_TELEMETRY_ENDPOINT"].split("/")
    with socket.create_connection(tuple(address[2].split(":")), 5) as raw:
        raw.sendall(b"POST /otel/v1/logs HTTP/1.1\r\nHost: x\r\nContent-Length: many\r\nConnection: close\r\n\r\n")
        raw.recv(100)
if bug == "asks-for-something-else":
    urllib.request.urlopen(os.environ["ARDIA_TEST_TELEMETRY_ENDPOINT"].replace("/otel/v1/logs", "/hello")).read()
try:
    socket.getaddrinfo("updates.example.com", 443)
except OSError:
    pass
if broken:
    os.execv(sys.executable, [sys.executable, os.path.abspath(__file__), "--type=gone"])
folders = [dumps] if bug != "reads-other-folders" else glob.glob(os.environ["HOME"] + "/*/Chromium/Ardia Crash Reports")
cursor = state["crashCursor"]
for dump in [d for folder in folders for d in sorted(glob.glob(folder + "/*.dmp"))]:
    created = os.path.getmtime(dump) * 1000
    if created <= state["crashCursor"] and bug != "ignores-cursor":
        continue
    cursor = max(cursor, created)
    process, name = os.path.basename(dump).split("-")[:2]
    frames = [{"image_offset": "0x1"}, {}, {}] if bug == "names-no-image" else [{"module": "libardia app.so", "image_offset": f"0x{n}000", "in_app": True} for n in (1, 2, 3)]
    version = "0.0.1" if bug == "wrong-version" else "9.9.9"
    where = data if bug == "leaks-path" else ""
    again = {"uuid": str(uuid.uuid4())} if bug == "repeats-the-same-report" else {}
    for _ in range(2 if bug in ("sends-twice", "repeats-the-same-report") else 1):
        send("$exception", source="native_crash", crash_process=process, crash_signal=name, crashed_version=version, note=where,
             crash_images=json.dumps([{"uuid": "ab" * 20} if bug == "names-no-image" else {"name": "libardia app.so", "uuid": "ab" * 20}]), **again, **{"$exception_list": "not json" if bug == "sends-broken-frames" else json.dumps([{"stacktrace": {"frames": frames}}])})
if state["sharing"] and bug != "forgets" and cursor > state["crashCursor"]:
    state["crashCursor"] = cursor
    with open(data + "/telemetry.tmp", "w") as pending:
        json.dump(state, pending)
    os.replace(data + "/telemetry.tmp", data + "/telemetry.json")
announce()
pause()
`;

function runFake(t, bug, cases, machine = null) {
  const dir = mkdtempSync(join(tmpdir(), "ardia-crash-fake-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const app = join(dir, "build/lib/ardia");
  mkdirSync(app, { recursive: true });
  writeFileSync(join(app, "ardia"), FAKE);
  writeFileSync(join(app, "ardia-launch"), '#!/usr/bin/env bash\nexec "$(dirname "$0")/ardia" "$@"\n');
  writeFileSync(join(app, "bug"), bug);
  for (const name of ["ardia", "ardia-launch"]) chmodSync(join(app, name), 0o755);
  const release = join(dir, `Ardia-9.9.9-linux-${process.arch}.tar.xz`);
  assert.equal(spawnSync("tar", ["-cJf", release, "-C", join(dir, "build"), "."], { env: { ...process.env, XZ_OPT: "-0" } }).status, 0);
  writeFileSync(`${release}.sha256`, createHash("sha256").update(readFileSync(release)).digest("hex"));
  mkdirSync(join(dir, "bin"));
  writeFileSync(join(dir, "bin/curl"), `#!/usr/bin/env bash\nwhile [ $# -gt 1 ]; do if [ "$1" = -o ]; then to=$2; fi; shift; done\ncp "${dir}/$(basename "$1")" "$to"\n`);
  chmodSync(join(dir, "bin/curl"), 0o755);
  const out = join(dir, "out");
  const renamed = machine ? ["unshare", "--uts", "bash", "-c", 'hostname "$1"; shift; exec "$@"', "renamed", machine] : [];
  const args = ["-n", ...renamed, "env", `PATH=${join(dir, "bin")}:${process.env.PATH}`, "bash", script, "--version", "9.9.9", "--out", out, "--no-install", "--repeat", "1", "--settle", "0", "--patience", "20", "--cases", cases];
  return new Promise((resolve) => {
    const child = spawn("sudo", args, { stdio: ["ignore", "pipe", "pipe"] });
    let text = "";
    for (const stream of [child.stdout, child.stderr]) stream.on("data", (chunk) => (text += chunk));
    child.on("close", (status) => {
      const written = join(out, "results.json");
      resolve({ status, text, results: existsSync(written) ? JSON.parse(readFileSync(written, "utf8")).results : null });
    });
  });
}

test("the help and the refusals work anywhere", () => {
  const run = (...args) => spawnSync("bash", [script, ...args], { encoding: "utf8" });
  assert.match(run("--help").stdout, /sudo bash crash-report-test\.sh --version/);
  for (const [args, problem] of [[[], /--version needs/], [["--version", "1.2.3; id"], /--version needs/], [["--nope"], /unknown option/], [["--version"], /needs a value/]]) {
    const refused = run(...args);
    assert.equal(refused.status, 2);
    assert.match(refused.stderr, problem);
  }
});

test("root never reads the settings the app can replace", () => {
  assert.doesNotMatch(readFileSync(script, "utf8"), /open\(f"\{(?:path|self\.home|lab\.home)\}[^"]*\.json"\)/);
});

test("the off case watches for a while after the daily count, and the fake app says it started last (#17913)", () => {
  const body = readFileSync(script, "utf8").match(/\ndef case_off\(lab\):\n([\s\S]*?)\n\n\n/)[1];
  const at = (text) => body.indexOf(text);
  assert.ok(at('named("daily_active"), options.patience') > 0 && at('named("daily_active"), options.patience') < at("lab.expect(0,"), "a request right after a late daily count would be missed");
  assert.match(FAKE, /\nannounce\(\)\npause\(\)\n$/, "a start the script has heard of means that everything it sends has arrived");
  assert.equal(FAKE.match(/send\("app_launched"\)/g).length, 1);
});

test("an app that breaks after a quit is no longer a browser process when it says it started", () => {
  const body = readFileSync(script, "utf8");
  assert.match(body, /and "--type=" not in line:\n\s+return pid/, "the script never takes a process with a type for the browser");
  const broken = FAKE.slice(FAKE.indexOf("\nif broken:"));
  assert.match(broken, /^\nif broken:\n    os\.execv\(sys\.executable, \[sys\.executable, os\.path\.abspath\(__file__\), "--type=gone"\]\)\n/);
  assert.match(FAKE, /\nif gone:\n    announce\(\)\n    os\._exit\(1\)\n/);
});

test("interrupting the fake app during a cursor save leaves readable settings", { skip: process.platform !== "linux" }, (t) => {
  const dir = mkdtempSync(join(tmpdir(), "ardia-crash-save-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const settings = join(dir, "telemetry.json");
  const original = { sharing: true, installId: "test", crashCursor: 0 };
  writeFileSync(settings, JSON.stringify(original));
  writeFileSync(join(dir, "bug"), "none");
  const dumps = join(dir, "Chromium/Ardia Crash Reports");
  mkdirSync(dumps, { recursive: true });
  const app = join(dir, "ardia");
  writeFileSync(app, FAKE);
  const interrupt = `
import json, os, runpy, socket, sys, time, urllib.request
socket.getaddrinfo = lambda *args: []
urllib.request.urlopen = lambda *args: None
time.sleep = lambda *args: os._exit(0)
json.dump = lambda *args: os._exit(31)
runpy.run_path(sys.argv[1])
`;
  const launch = () => spawnSync("python3", ["-c", interrupt, app], {
    env: { PATH: process.env.PATH, HOME: dir, ARDIA_DATA_DIR: dir, ARDIA_TEST_TELEMETRY_ENDPOINT: "http://127.0.0.1/" },
    encoding: "utf8",
    timeout: 10000,
  });
  const empty = launch();
  assert.equal(empty.status, 0, empty.error?.message ?? empty.stderr);
  writeFileSync(join(dumps, "browser-SIGSEGV-test.dmp"), "");
  const result = launch();
  assert.equal(result.status, 31, result.error?.message ?? result.stderr);
  assert.deepEqual(JSON.parse(readFileSync(settings, "utf8")), original);
});

test("the test page is asked for once, after the first frame", { skip: process.platform !== "linux" }, async (t) => {
  const openPage = readFileSync(script, "utf8").match(/^OPEN_PAGE = """\n(.*?)^"""$/ms)[1].replaceAll("\\\\n", "\\n");
  const dir = mkdtempSync(join(tmpdir(), "ardia-open-page-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const late = { error: { code: "failed", message: "Ardia didn't answer in time; the request may still run." } };
  const frame = (drawn) => ({ result: { windows: [{ category: "little", first_frame_drawn: true }, { category: "main", first_frame_drawn: drawn }] } });
  const unknown = { error: { code: "unknown_method", message: "There's no method debug.windows." } };
  const refused = { error: { code: "refused", message: "Control is off." } };
  const cases = {
    late: [0, [["hello", late], ["hello", {}], ["debug.windows", late], ["debug.windows", frame(false)], ["debug.windows", frame(true)], ["new_tab", {}]]],
    older: [0, [["hello", {}], ["debug.windows", unknown], ["new_tab", {}]]],
    refused: [1, [["hello", {}], ["debug.windows", refused]]],
    unanswered: [1, [["hello", {}], ["debug.windows", frame(true)], ["new_tab", late]]],
  };
  for (const [name, [status, exchange]] of Object.entries(cases)) {
    const asked = [];
    const server = createServer((socket) => {
      createInterface({ input: socket }).on("line", (line) => {
        const { id, method } = JSON.parse(line);
        const answer = exchange[asked.push(method) - 1]?.[1] ?? refused;
        socket.write(`${JSON.stringify({ id, result: {}, ...answer })}\n`);
      });
    });
    const path = join(dir, name);
    await new Promise((resolve) => server.listen(path, resolve));
    const child = spawn("python3", ["-c", openPage, path, "http://127.0.0.1/"], { stdio: "inherit" });
    const [code] = await once(child, "close");
    server.close();
    assert.deepEqual(asked, exchange.map(([method]) => method), name);
    assert.equal(code, status, name);
  }
});

describe("with a made-up app", { concurrency: 4, skip: !linux }, () => {
  test("an app that reports each crash once passes every case", async (t) => {
    const { status, text, results } = await runFake(t, "none", "on,abort,page,off,later,other");
    assert.equal(status, 0, text);
    assert.deepEqual(results.map(({ state }) => state), Array(6).fill("PASS"));
    const named = Object.fromEntries(results.map((result) => [result.case, result.report]));
    assert.equal(named.on.crash_signal, "SIGSEGV");
    assert.equal(named.page.crash_process, "renderer");
    assert.match(text, /Hosts looked up with sharing off: updates\.example\.com\n/);
  });

  test("an app whose children still carry its command line passes the on case", async (t) => {
    const { status, text, results } = await runFake(t, "forks-without-exec", "on");
    assert.equal(status, 0, text);
    assert.deepEqual(results.map(({ state }) => state), ["PASS"]);
  });

  for (const machine of ["FAIL", "case"]) {
    test(`a machine named ${machine} doesn't change the verdict`, async (t) => {
      const { status, text, results } = await runFake(t, "forgets", "on", machine);
      assert.equal(status, 1, text);
      assert.match(text, /^FAIL +on /m);
      assert.equal(results[0].state, "FAIL");
    });
  }

  test("an app that plants a link where its next folder goes gets nothing of root's", async (t) => {
    const target = join("/var/tmp", `ardia-planted-${process.pid}`);
    assert.equal(spawnSync("sudo", ["-n", "mkdir", "-m", "755", target]).status, 0);
    t.after(() => spawnSync("sudo", ["-n", "rm", "-r", target]));
    const { status, text } = await runFake(t, `plants-a-link ${target}`, "other");
    assert.notEqual(status, 0, text);
    assert.match(text, /couldn't write its own folder/);
    assert.equal(statSync(target).uid, 0);
    assert.deepEqual(readdirSync(target), []);
  });

  for (const [bug, name, problem] of [
    ["sends-twice", "on", /2 crash reports after the next start/],
    ["repeats-the-same-report", "on", /2 crash reports after the next start/],
    ["forgets", "on", /2 crash reports after a third start/],
    ["no-dump", "on", /0 dumps after SIGSEGV/],
    ["no-dump", "page", /0 dumps after the page crashed/],
    ["dump-on-quit", "on", /a normal quit left a crash dump/],
    ["breaks-after-a-quit", "on", /a normal quit left a crash dump; the browser process wasn't running/],
    ["wrong-version", "on", /crashed version 0\.0\.1/],
    ["reports-at-once", "on", /a crash report arrived before the next start/],
    ["sends-broken-frames", "on", /the report's frames or images can't be read/],
    ["leaks-path", "on", /the home folder was sent/],
    ["sends-when-off", "off", /sent with sharing off: .*app_launched/],
    ["forgets-the-daily-count", "off", /the anonymous daily count never arrived/],
    ["names-the-install-in-the-daily-count", "off", /the install ID was sent with sharing off/],
    ["tells-of-the-crash-in-the-daily-count", "off", /carried more than it may: crash_signal/],
    ["writes-beside-the-daily-count", "off", /carried something beside its fields/],
    ["gives-the-daily-count-no-id", "off", /carried no ID/],
    ["says-a-wrong-length", "off", /requests couldn't be read/],
    ["names-no-image", "on", /no frame points into an image/],
    ["gives-the-daily-count-another-id", "off", /or one that isn't its own/],
    ["sends-something-unreadable", "off", /[12] requests couldn't be read/],
    ["uploads-elsewhere", "off", /requests couldn't be read or went to another path/],
    ["sends-an-empty-envelope", "off", /requests couldn't be read/],
    ["asks-in-another-way", "off", /requests couldn't be read/],
    ["asks-for-something-else", "off", /requests couldn't be read or went to another path/],
    ["ignores-cursor", "later", /1 crash reports for a crash from before sharing/],
    ["reads-other-folders", "other", /1 crash reports from another data folder/],
  ]) {
    test(`an app that ${bug.replaceAll("-", " ")} fails the ${name} case`, async (t) => {
      const { status, text, results } = await runFake(t, bug, name);
      assert.equal(status, 1, text);
      assert.doesNotMatch(JSON.stringify(results), /\/var\/tmp\/ardia-crash-test|ardiacrash\d/);
      assert.match(text, problem);
    });
  }
});
