import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { browserProcess, noBrowserProcess, verifyLogoutSaves } from "./smoke-logout.mjs";

const URL_OPENED = "http://127.0.0.1:1/logout";

function folder(t) {
  const dir = mkdtempSync(join(tmpdir(), "smoke-logout-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  return dir;
}

function fakeClock() {
  let time = 0;
  return {
    now: () => time,
    wait: async (ms) => {
      time += ms;
    },
  };
}

function logout(dataDir, { saves = true, savedEarly = 0, endsAfterMs = 0, open = false, main = () => 42, noneLeft = () => {}, clock = fakeClock() } = {}) {
  const session = join(dataDir, "session.json");
  writeFileSync(session, "{}");
  let goneAt = Infinity;
  const signals = [];
  const results = [];
  const opened = [];
  const run = verifyLogoutSaves({
    dataDir,
    url: URL_OPENED,
    openTab: async (url) => {
      opened.push(url);
      if (opened.length <= savedEarly) writeFileSync(session, opened.join(" "));
    },
    main,
    kill: (pid, signal) => {
      signals.push([pid, signal]);
      if (saves) writeFileSync(session, opened.join(" "));
      writeFileSync(join(dataDir, "telemetry.json"), JSON.stringify({ sessionOpen: open }));
      goneAt = clock.now() + endsAfterMs;
    },
    exited: () => clock.now() >= goneAt,
    noneLeft,
    results,
    ...clock,
  });
  return { run, signals, results, opened };
}

test("a logout passes when the tab opened just before it is saved and the session is marked as ended", async (t) => {
  const { run, signals, results } = logout(folder(t));
  await run;
  assert.deepEqual(signals, [[42, "SIGTERM"]]);
  assert.match(results.join("\n"), /^PASS  logout/);
});

test("a logout fails when it loses the tab, leaves the session open or hangs", async (t) => {
  await assert.rejects(logout(folder(t), { saves: false }).run, /isn't in session\.json/);
  await assert.rejects(logout(folder(t), { open: true }).run, /isn't marked as ended/);
  await assert.rejects(logout(folder(t), { endsAfterMs: Infinity }).run, /still runs 60000 ms after SIGTERM/);
});

test("only the injected clock decides whether an unmarked session ran into the save limit, however long the test runner pauses", async (t) => {
  let paused = 0;
  t.mock.method(Date, "now", () => (paused += 60_000));
  for (const endsAfterMs of [0, 1_980]) {
    await assert.rejects(logout(folder(t), { open: true, endsAfterMs }).run, /isn't marked as ended/);
  }
  const slow = logout(folder(t), { open: true, endsAfterMs: 2_000 });
  await slow.run;
  assert.equal(slow.results.length, 1);
  assert.match(slow.results[0], /^PASS  logout.* not marked, since saving ran into its limit on this slow machine, Ardia gone after 2000 ms$/);
});

test("a slow machine that saves a tab before the signal gets another tab, and never fails for it", async (t) => {
  const some = logout(folder(t), { savedEarly: 2 });
  await some.run;
  assert.equal(some.opened.length, 3);
  assert.match(some.results.join("\n"), /150 ms after a tab opened/);
  await assert.rejects(logout(folder(t), { savedEarly: 2, saves: false }).run, /isn't in session\.json/);
  const all = logout(folder(t), { savedEarly: 10 });
  await all.run;
  assert.equal(all.opened.length, 10);
  assert.match(all.results.join("\n"), /each saved before the signal/);
});

function processes(t) {
  const procRoot = folder(t);
  const browser = join(procRoot, "ardia");
  const shell = join(procRoot, "bash");
  for (const file of [browser, shell]) writeFileSync(file, "");
  writeFileSync(join(procRoot, "uptime"), "100.00 50.00\n");
  const add = (pid, ppid, exe, cmdline, started = 9_950) => {
    mkdirSync(join(procRoot, String(pid)));
    symlinkSync(exe, join(procRoot, String(pid), "exe"));
    writeFileSync(join(procRoot, String(pid), "cmdline"), cmdline);
    writeFileSync(join(procRoot, String(pid), "stat"), `${pid} (a (b) c) S ${ppid} ${"0 ".repeat(17)}${started} 0\n`);
  };
  add(10, 1, shell, "bash\0ardia\0");
  const results = [];
  const clock = fakeClock();
  let waits = 0;
  const lookWith = (look) => (onWait = () => {}) => look({
    browser,
    results,
    procRoot,
    now: clock.now,
    wait: async (ms) => {
      await clock.wait(ms);
      waits += 1;
      onWait(waits);
    },
  });
  const end = (pid) => rmSync(join(procRoot, String(pid)), { recursive: true });
  return { add, browser, clock, end, find: lookWith(browserProcess), findNone: lookWith(noBrowserProcess), results, waits: () => waits };
}

test("the signal goes to the one main process, never to a child whose command line Chromium rewrote with spaces", async (t) => {
  const { add, browser, find, results, waits } = processes(t);
  add(11, 10, browser, "ardia\0--no-onboarding\0");
  add(12, 11, browser, "ardia\0--type=zygote\0");
  add(13, 12, browser, "/lib/ardia/ardia --type=renderer --lang=en\0\0\0");
  assert.equal(await find(), 11);
  assert.equal(waits(), 0);
  assert.deepEqual(results, []);
});

test("a helper that still looks like Ardia before it starts its own program is waited for and named", async (t) => {
  const { add, browser, end, find, results } = processes(t);
  add(11, 10, browser, "ardia\0--no-onboarding\0", 5_000);
  add(14, 11, browser, "ardia\0--no-onboarding\0");
  assert.equal(await find((waits) => waits === 3 && end(14)), 11);
  assert.equal(results.length, 1);
  assert.match(results[0], /^INFO  logout: .* gone within 60 ms: pid 14, 500 ms old, runs "ardia --no-onboarding", started by pid 11 "ardia --no-onboarding"$/);
});

test("a second Ardia that stays fails the logout and is described, and so does a missing one", async (t) => {
  const { add, browser, end, find } = processes(t);
  add(11, 10, browser, "ardia\0--no-onboarding\0", 5_000);
  add(15, 10, browser, "ardia\0--headless=new\0");
  await assert.rejects(find(), /2 main processes still run .* after 2000 ms, not 1; pid 11, 50000 ms old, .*; pid 15, 500 ms old, runs "ardia --headless=new", started by pid 10 "bash ardia"/);
  for (const pid of [11, 15]) end(pid);
  await assert.rejects(find(), /0 main processes still run/);
});

test("a second Ardia that starts after the first look and outlives the first fails the logout and is described, even when the tab is lost too", async (t) => {
  const { add, browser, clock, end, find, findNone } = processes(t);
  add(11, 10, browser, "ardia\0--no-onboarding\0", 5_000);
  const main = async () => {
    const pid = await find();
    add(15, 10, browser, "ardia\0--headless=new\0");
    return pid;
  };
  const noneLeft = () => {
    end(11);
    return findNone();
  };
  await assert.rejects(logout(folder(t), { saves: false, main, noneLeft, clock }).run, /1 main processes still run .* after 2000 ms, not 0; pid 15, 500 ms old, runs "ardia --headless=new", started by pid 10 "bash ardia"$/);
});

test("a child that is still ending after Ardia is waited for and named, and the wait isn't counted as Ardia's", async (t) => {
  const { add, browser, clock, end, findNone, results } = processes(t);
  add(12, 1, browser, "");
  const ended = logout(folder(t), { clock, noneLeft: () => findNone((waits) => waits === 3 && end(12)) });
  await ended.run;
  assert.equal(results.length, 1);
  assert.match(results[0], /^INFO  logout: .* gone within 60 ms: pid 12, 500 ms old, /);
  assert.match(ended.results.join("\n"), /^PASS  logout.* Ardia gone after 0 ms$/);
});

test("the main process is found before the tab opens, so waiting for it can't give the tab time to be saved", async (t) => {
  const order = [];
  const dataDir = folder(t);
  writeFileSync(join(dataDir, "session.json"), "{}");
  await verifyLogoutSaves({
    dataDir,
    url: URL_OPENED,
    main: async () => order.push("main") && 42,
    openTab: async (url) => order.push("tab") && writeFileSync(join(dataDir, "session.json"), url),
    kill: () => order.push("kill"),
    exited: () => true,
    noneLeft: () => {},
    results: [],
    ...fakeClock(),
  });
  assert.deepEqual([order[0], order[1], order.at(-1)], ["main", "tab", "kill"]);
});
