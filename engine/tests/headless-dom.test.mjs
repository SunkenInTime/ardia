import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

import { dumpDom, dumpEnd, profileProcesses, stopTree, windowsArgs } from "./headless-dom.mjs";

function fakeChrome(t, source) {
  const dir = mkdtempSync(join(tmpdir(), "headless-dom-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const path = join(dir, "chrome.mjs");
  writeFileSync(path, source);
  return {
    dir,
    run: (marker, timeoutMs, options = {}) => dumpDom(process.execPath, [path, dir], { marker, timeoutMs, ...options }),
  };
}

function fakeClock() {
  let now = 0;
  let nextId = 1;
  const pending = new Map();
  const waiters = [];
  const notify = () => {
    for (let i = waiters.length - 1; i >= 0; i -= 1) {
      if (waiters[i].matches()) {
        const [{ resolve }] = waiters.splice(i, 1);
        resolve();
      }
    }
  };
  const hasTimer = (ms) => {
    for (const timer of pending.values()) {
      if (timer.ms === ms) return true;
    }
    return false;
  };
  return {
    now: () => now,
    pending: () => pending.size,
    hasTimer,
    setTimer: (run, ms) => {
      const id = nextId;
      nextId += 1;
      pending.set(id, { id, at: now + ms, ms, run });
      notify();
      return id;
    },
    clearTimer: (id) => {
      pending.delete(id);
    },
    waitForTimer: (ms, until) => {
      if (hasTimer(ms)) return Promise.resolve();
      return new Promise((resolve) => {
        const entry = { matches: () => hasTimer(ms), resolve };
        waiters.push(entry);
        const cancel = () => {
          const index = waiters.indexOf(entry);
          if (index !== -1) waiters.splice(index, 1);
          resolve();
        };
        until?.then(cancel, cancel);
      });
    },
    advance: (ms) => {
      const target = now + ms;
      while (true) {
        let next = null;
        for (const timer of pending.values()) {
          if (timer.at <= target && (!next || timer.at < next.at || (timer.at === next.at && timer.id < next.id))) {
            next = timer;
          }
        }
        if (!next) break;
        pending.delete(next.id);
        now = next.at;
        next.run();
      }
      now = target;
    },
  };
}

async function waitForFile(path, until, withinMs = 10_000) {
  let stopped = false;
  until?.then(() => { stopped = true; }, () => { stopped = true; });
  const deadline = performance.now() + withinMs;
  while (!existsSync(path) && !stopped) {
    if (performance.now() > deadline) return false;
    await new Promise((resolve) => setTimeout(resolve, 10));
  }
  return existsSync(path);
}

function killPidFile(path) {
  if (!existsSync(path)) return;
  const pid = Number(readFileSync(path, "utf8").trim());
  if (!Number.isInteger(pid) || pid <= 0) return;
  try {
    process.kill(pid, "SIGKILL");
  } catch (error) {
    if (error.code !== "ESRCH") throw error;
  }
}

const signalable = (pid) => {
  try {
    process.kill(pid, 0);
    return true;
  } catch (error) {
    return error.code === "EPERM";
  }
};

const unixState = (pid) => {
  if (existsSync(`/proc/${pid}/stat`)) {
    try {
      const stat = readFileSync(`/proc/${pid}/stat`, "utf8");
      return stat.slice(stat.lastIndexOf(")") + 2).split(" ")[0];
    } catch {
      return "";
    }
  }
  return spawnSync("ps", ["-o", "stat=", "-p", String(pid)], { encoding: "utf8" }).stdout.trim();
};

const alive = (pid) => {
  if (process.platform === "win32") return signalable(pid);
  const state = unixState(pid);
  return state !== "" && !state.startsWith("Z") && !state.startsWith("X");
};

async function stops(pid, withinMs = 10_000) {
  const until = performance.now() + withinMs;
  while (alive(pid)) {
    if (performance.now() > until) return false;
    await new Promise((settle) => setTimeout(settle, 50));
  }
  return true;
}

const document = (marker, body = '<pre id="out">ok</pre>') => `<html><head></head><body>${body}${marker.replace("</body></html>", "")}</body></html>\n`;

test("a Chrome that dumps the document and then hangs in its teardown answers at once, and none of its processes outlive the dump", async (t) => {
  const { marker } = dumpEnd();
  const chrome = fakeChrome(t, `
import { spawn } from "node:child_process";
import { writeFileSync } from "node:fs";
import { join } from "node:path";
const helper = spawn(process.execPath, ["-e", "setTimeout(() => {}, 60000)"], { stdio: "ignore" });
writeFileSync(join(process.argv[2], "helper.pid"), String(helper.pid));
process.stdout.write(${JSON.stringify(document(marker))});
setTimeout(() => process.exit(2), 60000);
`);
  const clock = fakeClock();
  let stoppedWhileRunning = false;
  try {
    const dom = await chrome.run(marker, 20_000, {
      setTimer: clock.setTimer,
      clearTimer: clock.clearTimer,
      stop: (child, options) => {
        if (child.exitCode === null && child.signalCode === null) stoppedWhileRunning = true;
        stopTree(child, options);
      },
    });
    assert.equal(stoppedWhileRunning, true, "waited for the hung teardown");
    assert.match(dom, /<pre id="out">ok<\/pre>/);
    assert.equal(clock.pending(), 0);
    const helper = Number(readFileSync(join(chrome.dir, "helper.pid"), "utf8"));
    assert.equal(await stops(helper), true, `the helper ${helper} outlived the dump`);
  } finally {
    killPidFile(join(chrome.dir, "helper.pid"));
  }
});

test("a closing html tag inside a script, even at a chunk boundary, is not the end of the document", async (t) => {
  const { marker } = dumpEnd();
  const head = `<html><head><script>const s = "${"x".repeat(65536 - 40)}</html>`;
  const rest = `";</script></head><body><pre id="out">whole</pre>${marker.replace("</body></html>", "")}</body></html>\n`;
  const chrome = fakeChrome(t, `
process.stdout.write(${JSON.stringify(head)}, () => {
  setTimeout(() => process.stdout.write(${JSON.stringify(rest)}, () => process.exit(0)), 50);
});
`);
  const clock = fakeClock();
  const dom = await chrome.run(marker, 20_000, { setTimer: clock.setTimer, clearTimer: clock.clearTimer });
  assert.match(dom, /<pre id="out">whole<\/pre>/);
  assert.ok(dom.includes(marker));
  assert.ok(dom.length > 65_536, `the fixture split only ${dom.length} bytes`);
  assert.equal(clock.pending(), 0);
});

test("a Chrome that crashes after a closing html tag inside a script fails instead of passing a partial document", async (t) => {
  const { marker } = dumpEnd();
  const chrome = fakeChrome(t, `
process.stdout.write('<html><head><script>const s = "</html>', () => process.exit(2));
`);
  const clock = fakeClock();
  await assert.rejects(
    chrome.run(marker, 20_000, { setTimer: clock.setTimer, clearTimer: clock.clearTimer }),
    /exited \(code 2, signal null\) before dumping a complete document/,
  );
  assert.equal(clock.pending(), 0);
});

test("a crash fails at once even when a helper that escaped the tree kill still holds stdout open", async (t) => {
  const { marker } = dumpEnd();
  const chrome = fakeChrome(t, `
import { spawn } from "node:child_process";
import { writeFileSync } from "node:fs";
import { join } from "node:path";
const helper = spawn(process.execPath, ["-e", "setTimeout(() => {}, 60000)"], { detached: true, stdio: ["ignore", "inherit", "inherit"] });
writeFileSync(join(process.argv[2], "helper.pid"), String(helper.pid));
process.stdout.write("<html><head>", () => process.exit(2));
`);
  const clock = fakeClock();
  const outcome = chrome.run(marker, 20_000, { drainMs: 500, setTimer: clock.setTimer, clearTimer: clock.clearTimer });
  outcome.catch(() => {});
  try {
    await clock.waitForTimer(500, outcome);
    assert.equal(clock.hasTimer(500), true, "did not enter the drain window");
    clock.advance(500);
    await assert.rejects(outcome, /exited \(code 2, signal null\) before dumping a complete document/);
    const helper = Number(readFileSync(join(chrome.dir, "helper.pid"), "utf8"));
    assert.equal(alive(helper), true, "waited for the helper holding stdout");
    assert.equal(clock.pending(), 0);
  } finally {
    killPidFile(join(chrome.dir, "helper.pid"));
  }
});

test("a Chrome that exits before dumping a document is a failure that says why", async (t) => {
  const { marker } = dumpEnd();
  const chrome = fakeChrome(t, `
process.stderr.write("profile is locked\\n", () => process.exit(21));
`);
  await assert.rejects(chrome.run(marker, 20_000), /exited \(code 21, signal null\) before dumping a complete document: profile is locked/);
});

test("a Chrome that never finishes its document fails at the timeout", async (t) => {
  const { marker } = dumpEnd();
  const chrome = fakeChrome(t, `
import { writeFileSync } from "node:fs";
import { join } from "node:path";
process.stdout.write("<html><body>", () => {
  writeFileSync(join(process.argv[2], "ready"), "1");
});
setTimeout(() => {}, 60000);
`);
  const clock = fakeClock();
  const outcome = chrome.run(marker, 600, { setTimer: clock.setTimer, clearTimer: clock.clearTimer });
  outcome.catch(() => {});
  assert.equal(await waitForFile(join(chrome.dir, "ready"), outcome), true, "fake Chrome did not signal readiness");
  clock.advance(599);
  assert.equal(clock.hasTimer(600), true);
  clock.advance(1);
  await assert.rejects(outcome, /dumped no complete document within 600 ms/);
  assert.equal(clock.pending(), 0);
});

test("a binary that cannot be started is reported", async () => {
  const { marker } = dumpEnd();
  await assert.rejects(dumpDom(join(tmpdir(), "no-such-chrome-binary"), [], { marker, timeoutMs: 5_000 }), /ENOENT/);
});

test("the end marker only exists once the page has run, never in the script that writes it", () => {
  const { script, marker } = dumpEnd();
  assert.ok(!script.includes(marker.slice(0, marker.indexOf("></i>"))), "the script carries the whole marker");
  assert.match(marker, /^<i id="dump-end-[0-9a-f]{24}"><\/i><\/body><\/html>$/);
});

test("a crash recorded during the drain is reported as that crash even when the dump deadline passes first", async (t) => {
  const { marker } = dumpEnd();
  const chrome = fakeChrome(t, `
import { spawn } from "node:child_process";
import { writeFileSync } from "node:fs";
import { join } from "node:path";
const helper = spawn(process.execPath, ["-e", "setTimeout(() => {}, 60000)"], { detached: true, stdio: ["ignore", "inherit", "inherit"] });
writeFileSync(join(process.argv[2], "helper.pid"), String(helper.pid));
process.stdout.write("<html><head>", () => process.exit(2));
`);
  const clock = fakeClock();
  const outcome = chrome.run(marker, 350, { drainMs: 500, setTimer: clock.setTimer, clearTimer: clock.clearTimer });
  let settled = false;
  outcome.then(() => { settled = true; }, () => { settled = true; });
  try {
    await clock.waitForTimer(500, outcome);
    assert.equal(clock.hasTimer(500), true, "did not enter the drain window");
    clock.advance(350);
    await new Promise((resolve) => setImmediate(resolve));
    assert.equal(settled, false, "dump deadline fired after exit was already recorded");
    clock.advance(150);
    await assert.rejects(outcome, /exited \(code 2, signal null\) before dumping a complete document/);
    const helper = Number(readFileSync(join(chrome.dir, "helper.pid"), "utf8"));
    assert.equal(alive(helper), true, "the helper exited before the drain finished");
    assert.equal(clock.pending(), 0);
  } finally {
    killPidFile(join(chrome.dir, "helper.pid"));
  }
});

test("a Chrome that cannot be stopped is reported, and it does not keep Node running after the failure", async (t) => {
  const dir = mkdtempSync(join(tmpdir(), "headless-dom-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const fake = join(dir, "chrome.mjs");
  const pidFile = join(dir, "fake.pid");
  writeFileSync(fake, `import { renameSync, writeFileSync } from "node:fs";
process.stdout.write("<html><body>", () => {
  writeFileSync(process.argv[2] + ".tmp", String(process.pid));
  renameSync(process.argv[2] + ".tmp", process.argv[2]);
});
setTimeout(() => {}, 60000);
`);
  const runner = join(dir, "runner.mjs");
  const helper = new URL("./headless-dom.mjs", import.meta.url).href;
  writeFileSync(runner, `import { existsSync } from "node:fs";
import { dumpDom } from ${JSON.stringify(helper)};
const pending = new Map();
let nextId = 1;
let now = 0;
let settled = false;
const setTimer = (run, ms) => {
  const id = nextId++;
  const handle = setTimeout(() => {}, 60000);
  pending.set(id, { id, at: now + ms, run, handle });
  return id;
};
const clearTimer = (id) => {
  const entry = pending.get(id);
  if (!entry) return;
  clearTimeout(entry.handle);
  pending.delete(id);
};
const advance = (ms) => {
  const target = now + ms;
  while (true) {
    let next = null;
    for (const timer of pending.values()) {
      if (timer.at <= target && (!next || timer.at < next.at || (timer.at === next.at && timer.id < next.id))) {
        next = timer;
      }
    }
    if (!next) break;
    clearTimeout(next.handle);
    pending.delete(next.id);
    now = next.at;
    next.run();
  }
  now = target;
};
dumpDom(process.execPath, [${JSON.stringify(fake)}, ${JSON.stringify(pidFile)}], {
  marker: "<i id=never></i>",
  timeoutMs: 300,
  stopMs: 250,
  stop: () => {},
  setTimer,
  clearTimer,
}).then(
  () => {
    settled = true;
    console.log("resolved");
  },
  (error) => {
    settled = true;
    console.log("rejected " + error.message);
  },
);
const drive = () => {
  if (settled) return;
  if (!existsSync(${JSON.stringify(pidFile)})) {
    setTimeout(drive, 10);
    return;
  }
  advance(300);
  setImmediate(() => advance(250));
};
drive();
`);
  try {
    const result = spawnSync(process.execPath, [runner], { encoding: "utf8", timeout: 20_000 });
    assert.equal(result.signal, null, "the runner had to be killed: the unstoppable Chrome kept Node running");
    assert.equal(result.status, 0, result.stderr);
    assert.match(result.stdout, /^rejected .* did not close within 250 ms of being stopped/);
  } finally {
    killPidFile(pidFile);
  }
});

test("Windows command lines split into arguments the way CommandLineToArgvW does", () => {
  assert.deepEqual(windowsArgs('chrome.exe --headless "--user-data-dir=C:\\Temp\\run\\profile copy" --dump-dom'),
    ["chrome.exe", "--headless", "--user-data-dir=C:\\Temp\\run\\profile copy", "--dump-dom"]);
  assert.deepEqual(windowsArgs('a --user-data-dir="C:\\Program Files\\x" b'), ["a", "--user-data-dir=C:\\Program Files\\x", "b"]);
  assert.deepEqual(windowsArgs('a "b\\"c" d\\\\"e f"'), ["a", 'b"c', "d\\e f"]);
  assert.deepEqual(windowsArgs('a  "" b'), ["a", "", "b"]);
  assert.deepEqual(windowsArgs("a\tb"), ["a", "b"]);
  assert.deepEqual(windowsArgs("chrome.exe\u00A0--user-data-dir=C:\\Temp\\run\\profile"), ["chrome.exe\u00A0--user-data-dir=C:\\Temp\\run\\profile"]);
  assert.deepEqual(windowsArgs("a --user-data-dir=C:\\Temp\\caf\u00E9\u00A0x b"), ["a", "--user-data-dir=C:\\Temp\\caf\u00E9\u00A0x", "b"]);
});

test("the Windows profile fallback picks only processes whose --user-data-dir is exactly this run's profile", () => {
  const profile = "C:\\Temp\\run\\profile";
  const rows = [
    { ProcessId: 10, CommandLine: `chrome.exe --headless "--user-data-dir=${profile} copy" --dump-dom` },
    { ProcessId: 11, CommandLine: `chrome.exe --headless "--user-data-dir=${profile}" --dump-dom` },
    { ProcessId: 12, CommandLine: `chrome.exe --type=renderer --user-data-dir=${profile} --lang=en` },
    { ProcessId: 13, CommandLine: `chrome.exe --user-data-dir="${profile}" --type=gpu-process` },
    { ProcessId: 14, CommandLine: `chrome.exe --user-data-dir=${profile}2` },
    { ProcessId: 15, CommandLine: `node.exe runner.mjs --user-data-dir=${profile}` },
    { ProcessId: 16, CommandLine: null },
  ];
  assert.deepEqual(profileProcesses(rows, profile, 15), [11, 12, 13]);
  assert.deepEqual(profileProcesses({ ProcessId: 12, CommandLine: `x --user-data-dir=${profile}` }, profile, 1), [12]);
});

test("on Windows the tree is stopped with a bounded taskkill, and the profile fallback stops each exact match with its own bounded taskkill", () => {
  const calls = [];
  const profile = "C:\\Users\\a\u2019b\\Temp\\ubo-hiding-cleanup-x\\profile";
  const listing = JSON.stringify([
    { ProcessId: 501, CommandLine: `chrome.exe --type=renderer "--user-data-dir=${profile}"` },
    { ProcessId: 502, CommandLine: `chrome.exe "--user-data-dir=${profile} copy"` },
    { ProcessId: process.pid, CommandLine: `node.exe --user-data-dir=${profile}` },
  ]);
  const child = { pid: 4242, kill: () => calls.push(["kill"]) };
  stopTree(child, {
    profile,
    windows: true,
    run: (command, args, options) => {
      calls.push([command, args, options]);
      if (command === "powershell") return { status: 0, stdout: listing };
      return { status: args[0] === "/PID" && args[1] === "4242" ? 128 : 0 };
    },
  });
  assert.deepEqual(calls.map(([command, args]) => [command, ...(args ?? [])].slice(0, 3).join(" ")),
    ["taskkill /PID 4242", "powershell -NoProfile -NonInteractive", "taskkill /PID 501", "kill"]);
  for (const [, , options] of calls.slice(0, 3)) assert.equal(options.timeout, 3_000);
  assert.ok(!calls[1][1].at(-1).includes(profile), "the profile path is in the PowerShell source");
  assert.ok(calls[1][1].at(-1).startsWith("[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false);"), "the listing does not force UTF-8 output");
  assert.equal(calls[1][2].encoding, "utf8");
  calls.length = 0;
  stopTree(child, { profile, windows: true, run: (command, args, options) => (calls.push([command, args, options]), { status: 0 }) });
  assert.deepEqual(calls.map(([command]) => command), ["taskkill", "kill"]);
});
