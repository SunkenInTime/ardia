import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { browserProcess, verifyLogoutSaves } from "./smoke-logout.mjs";

const URL_OPENED = "http://127.0.0.1:1/logout";

function folder(t) {
  const dir = mkdtempSync(join(tmpdir(), "smoke-logout-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  return dir;
}

function logout(dataDir, { saves = true, savedEarly = 0, ends = true, open = false } = {}) {
  const session = join(dataDir, "session.json");
  writeFileSync(session, "{}");
  let gone = false;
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
    main: () => 42,
    kill: (pid, signal) => {
      signals.push([pid, signal]);
      if (saves) writeFileSync(session, opened.join(" "));
      writeFileSync(join(dataDir, "telemetry.json"), JSON.stringify({ sessionOpen: open }));
      gone = ends;
    },
    exited: () => gone,
    results,
    limitMs: 100,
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
  await assert.rejects(logout(folder(t), { ends: false }).run, /still runs/);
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

test("the signal goes to the one main process, never to a page or the launcher", (t) => {
  const dir = folder(t);
  const browser = join(dir, "chrome");
  const shell = join(dir, "bash");
  for (const file of [browser, shell]) writeFileSync(file, "");
  const process = (pid, exe, cmdline) => {
    mkdirSync(join(dir, String(pid)));
    symlinkSync(exe, join(dir, String(pid), "exe"));
    writeFileSync(join(dir, String(pid), "cmdline"), cmdline);
  };
  process(10, shell, "bash\0ardia\0");
  process(11, browser, "chrome\0--no-onboarding\0");
  process(12, browser, "chrome\0--type=renderer\0");
  const find = (pids) => browserProcess({ pids, browser, procRoot: dir });
  assert.equal(find([10, 11, 12, 13]), 11);
  assert.throws(() => find([10, 12]), /0 main processes/);
});
