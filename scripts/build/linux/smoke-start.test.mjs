import assert from "node:assert/strict";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fakeApp, paintedScreen } from "./smoke-fixtures.mjs";
import { runSmoke } from "./smoke.mjs";
import { FirstFrameTimeout, mainProcess, ranOutOfTime, saveMainThreadStack, waitForFirstFrame } from "./smoke-start.mjs";

const notInTime = () => Object.assign(new Error("control method failed: failed - Ardia didn't answer in time; the request may still run."), { code: "failed" });
const drawn = (first_frame_drawn, category = "main") => ({ windows: [{ category, first_frame_drawn }] });

function folder(t) {
  const dir = mkdtempSync(join(tmpdir(), "smoke-start-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  return dir;
}

function clocked(answers, options = {}) {
  let time = 0;
  const asked = [];
  const waiting = waitForFirstFrame({
    launchedAt: -1_000,
    now: () => time,
    wait: async (ms) => {
      time += ms;
    },
    request: async (method) => {
      asked.push(method);
      const answer = answers.length > 1 ? answers.shift() : answers[0];
      if (answer !== "late") return answer;
      time += 5_000;
      throw notInTime();
    },
    ...options,
  });
  return { waiting, asked };
}

test("the wait ends with the main window's first frame, not another window's", async () => {
  const { waiting, asked } = clocked([drawn(false), drawn(true, "settings"), drawn(true)]);
  assert.deepEqual((await waiting).lines, ["PASS  first frame -> drawn 1.2 s after the launch"]);
  assert.deepEqual(asked, Array(3).fill("debug.windows"));
});

test("a slow start passes, says how long it took and keeps one stack from the moment it was stuck", async () => {
  let stacks = 0;
  const { waiting } = clocked(["late", "late", drawn(true)], { onUnanswered: async () => void (stacks += 1) });
  const { lines, tookMs, unanswered } = await waiting;
  assert.deepEqual([stacks, unanswered, tookMs], [1, 2, 11_200]);
  assert.match(lines.join("\n"), /WARN {2}slow start: the first frame took 11\.2 s, over 5\.0 s, and 2 request\(s\) got no answer meanwhile/);
});

test("an Ardia that never draws or never answers fails at the limit", async () => {
  for (const [answer, reached] of [[drawn(false), /hasn't drawn yet/], ["late", /still waiting for an answer/]]) {
    await assert.rejects(clocked([answer]).waiting, (error) => error instanceof FirstFrameTimeout && /no first frame within 30\.0 s/.test(error.message) && reached.test(error.message));
  }
  await assert.rejects(clocked([{ status: "?" }]).waiting, /named no windows/);
});

test("only a request that ran out of time asks for a stack", () => {
  class Late extends Error {}
  assert.ok(ranOutOfTime(notInTime()) && ranOutOfTime(new FirstFrameTimeout("x")) && ranOutOfTime(new Late("x"), Late));
  assert.ok(!ranOutOfTime(new Error("tab did not load"), Late));
});

test("the stack is taken from this launch's main process, whatever title Chromium gave it and its children", (t) => {
  const procRoot = folder(t);
  const [browser, shell, crashpad] = ["ardia", "bash", "chrome_crashpad_handler"].map((name) => {
    writeFileSync(join(procRoot, name), "");
    return join(procRoot, name);
  });
  const rows = [];
  const process = (pid, ppid, exe, zombie = false) => {
    mkdirSync(join(procRoot, String(pid)));
    symlinkSync(exe, join(procRoot, String(pid), "exe"));
    rows.unshift({ pid, ppid, zombie });
  };
  process(10, 1, shell);
  process(11, 10, browser);
  process(12, 1, crashpad);
  process(13, 11, browser);
  process(14, 13, browser);
  process(15, 11, browser);
  process(90, 1, browser);
  assert.equal(mainProcess({ rootPid: 10, rows, browser, procRoot }), 11);
  assert.equal(mainProcess({ rootPid: 11, rows, browser, procRoot }), 11);
  assert.throws(() => mainProcess({ rootPid: 12, rows, browser, procRoot }), /0 topmost processes run .* among this launch's 1, not 1/);
});

test("the stack is saved whole and its first frames are shown", async (t) => {
  const dir = folder(t);
  const debuggerPath = join(dir, "gdb");
  writeFileSync(debuggerPath, '#!/bin/sh\necho "[New LWP 7]"\ni=0; while [ $i -lt 20 ]; do echo "#$i  0x1 in frame_$i ()"; i=$((i+1)); done\necho "asked for ${*}"\n');
  chmodSync(debuggerPath, 0o755);
  const lines = await saveMainThreadStack({ findPid: () => 4242, file: "stack.txt", outRoot: dir, debuggerPath });
  const saved = readFileSync(join(dir, "stack.txt"), "utf8");
  assert.match(saved, /#19 {2}0x1 in frame_19/);
  assert.match(saved, /thread apply 1 bt 80 .*-p 4242/);
  assert.equal(lines.length, 16);
  assert.match(lines[1], /INFO {4}#0 {2}0x1 in frame_0/);
  const gone = await saveMainThreadStack({ findPid: () => { throw new Error("0 main processes"); }, file: "gone.txt", outRoot: dir, debuggerPath });
  assert.deepEqual(gone, ["INFO  the main thread's stack wasn't saved: 0 main processes"]);
});

async function smoke(t, behaviour, options = {}) {
  const dir = folder(t);
  const runtime = join(dir, "app/lib/ardia");
  mkdirSync(runtime, { recursive: true });
  writeFileSync(join(runtime, "libardia_app.so"), "so");
  const chrome = join(runtime, "chrome");
  writeFileSync(chrome, fakeApp(0, behaviour));
  chmodSync(chrome, 0o755);
  const out = join(dir, "out");
  const failure = await runSmoke({ app: join(dir, "app"), out, timeoutSeconds: 10, requireUbo: false, layoutOnly: false, xvfb: false, features: false, menu: false, sampleScreen: paintedScreen, ...options }).then(() => null, (error) => error);
  const trace = existsSync(`${chrome}.trace`) ? readFileSync(`${chrome}.trace`, "utf8").trim().split("\n") : [];
  return { failure, trace, text: readFileSync(join(out, "smoke.md"), "utf8") };
}

test("the package test opens its tab only after the first frame, however late that is", async (t) => {
  const { failure, trace, text } = await smoke(t, { timeoutFrame: 1, framesUntilDrawn: 2 });
  assert.equal(failure, null, text);
  assert.deepEqual(trace.slice(0, 7), ["hello", "status", "debug.windows", "debug.windows", "debug.windows", "debug.windows", "new_tab"]);
  assert.match(text, /PASS {2}first frame -> drawn/);
});

test("every Linux script that opens a tab or URL waits for the first frame", () => {
  const home = new URL("./", import.meta.url);
  const programs = readdirSync(home, { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile() && /\.(mjs|py|sh)$/.test(entry.name) && !/\.test\.mjs$|^test_|-fixtures\.mjs$/.test(entry.name))
    .flatMap(({ name, parentPath }) => readFileSync(join(parentPath, name), "utf8").split(/<<["']PY["']\n/).map((text, part) => ({ name: `${name}#${part}`, text })))
    .filter(({ text }) => /["'](?:new_tab|open_url)["']/.test(text));
  assert.deepEqual(programs.map(({ name }) => name).sort(), ["crash-report-test.sh#1", "drm-check.mjs#0", "flatpak-install-test.sh#1", "flatpak-install-test.sh#2", "location-check.mjs#0", "reauth-check.mjs#0", "smoke.mjs#0"]);
  for (const { name, text } of programs) assert.match(text, /waitForFirstFrame\(|first_frame_drawn/, `${name} opens a tab or URL without waiting for the first frame`);
});

test("a stuck Ardia still fails: without a first frame no tab is asked for, and a late answer after it isn't forgiven", async (t) => {
  const never = await smoke(t, { framesUntilDrawn: Infinity }, { firstFrameLimitMs: 400 });
  assert.match(never.failure.message, /drew no first frame within 0\.4 s/);
  assert.ok(!never.trace.includes("new_tab"));
  const late = await smoke(t, { timeoutNewTab: 1 });
  assert.match(late.failure.message, /new_tab failed: failed - Ardia didn't answer in time/);
  assert.equal(late.trace.filter((method) => method === "new_tab").length, 1);
  for (const { text } of [never, late]) assert.match(text, /FAIL .*\nINFO {2}the main thread's stack wasn't saved/);
});
