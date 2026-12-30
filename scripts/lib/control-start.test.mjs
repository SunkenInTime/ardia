import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, readdirSync, rmSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { dirname, join, relative } from "node:path";
import { createInterface } from "node:readline";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { connectControlSocket } from "../dev/agent/film-flow-lib.mjs";
import { waitStarted } from "../dev/verify-packaged-features.mjs";
import { START_LIMIT_MS, waitForStart } from "./control-start.mjs";

const NOT_IN_TIME = Object.assign(new Error("control method hello failed: failed - Ardia didn't answer in time; the request may still run."), { code: "failed" });
const HELLO = { app: "Ardia", version: "0.2.53" };
const STARTED = { started: true, windows: 1 };

function slowApp({ socketAt = 0, answersAt = 0, windowAt = 0, answerLimit = 5_000 } = {}) {
  let time = 0;
  const asked = [];
  return {
    asked,
    now: () => time,
    wait: async (ms) => { time += ms; },
    connect: async () => (time >= socketAt ? {} : null),
    request: async (method) => {
      asked.push(method);
      if (time < answersAt) {
        const left = answersAt - time;
        time += Math.min(left, answerLimit);
        if (left > answerLimit) throw NOT_IN_TIME;
      }
      return method === "hello" ? HELLO : { started: time >= windowAt, windows: time >= windowAt ? 1 : 0 };
    },
  };
}

test("an app whose main thread is busy longer than its own answer limit still counts as starting", async () => {
  const app = slowApp({ socketAt: 3_000, answersAt: 24_000, windowAt: 30_000 });
  assert.deepEqual(await waitForStart({ ...app, protocol: 4 }), { hello: HELLO, status: STARTED });
  assert.ok(app.now() >= 30_000 && app.now() < START_LIMIT_MS);
});

test("socket, hello and first window share one limit", async () => {
  for (const slow of [{ socketAt: Infinity }, { answersAt: Infinity }, { windowAt: Infinity }, { socketAt: 60_000, answersAt: 200_000 }]) {
    const app = slowApp(slow);
    await assert.rejects(waitForStart({ ...app, protocol: 4 }), /didn't finish starting in time/);
    assert.ok(app.now() >= START_LIMIT_MS && app.now() <= START_LIMIT_MS + 5_200, `${JSON.stringify(slow)} gave up at ${app.now()}`);
  }
});

test("any other answer fails at once", async () => {
  for (const [error, expected] of [
    [Object.assign(new Error("control method hello failed: failed - Control is off."), { code: "failed" }), /Control is off/],
    [Object.assign(new Error("control socket closed before replying"), { code: "closed" }), /closed before replying/],
  ]) {
    const app = slowApp();
    await assert.rejects(waitForStart({ ...app, protocol: 4, request: async () => { throw error; } }), expected);
    assert.equal(app.now(), 0);
  }
  await assert.rejects(waitForStart({ ...slowApp(), protocol: 4, request: async () => ({ app: "Other" }) }), /hello returned/);
  await assert.rejects(waitForStart({ ...slowApp({ socketAt: Infinity }), protocol: 4, alive: () => { throw new Error("Ardia exited"); } }), /Ardia exited/);
});

test("the film tool's own socket client waits through a busy start, and stops at any other answer", async (t) => {
  const folder = mkdtempSync(join(tmpdir(), "ardia-start-"));
  const answers = [];
  const server = createServer((socket) => {
    createInterface({ input: socket }).on("line", (line) => {
      const { id, method } = JSON.parse(line);
      const error = answers.shift();
      socket.write(`${JSON.stringify(error ? { id, error } : { id, result: method === "hello" ? HELLO : STARTED })}\n`);
    });
  });
  const path = join(folder, "control.sock");
  await new Promise((ready) => server.listen(path, ready));
  const client = await connectControlSocket(path);
  t.after(() => {
    client.close();
    server.close();
    rmSync(folder, { recursive: true, force: true });
  });
  let id = 0;
  const start = () => waitForStart({ request: (method, params) => client.request(++id, method, params), protocol: 4, wait: async () => {} });
  const busy = { code: "failed", message: "Ardia didn't answer in time; the request may still run." };
  answers.push(busy, busy);
  assert.deepEqual(await start(), { hello: HELLO, status: STARTED });
  assert.equal(id, 4);
  answers.push({ code: "disabled", message: "Control is off." });
  await assert.rejects(start(), { code: "disabled", message: "disabled: Control is off." });
});

test("the packaged feature checks wait for a busy app within the same limit", async () => {
  const app = slowApp({ answersAt: 24_000, windowAt: 30_000 });
  await waitStarted({ call: app.request }, app);
  assert.ok(app.now() >= 30_000);
  const stuck = slowApp({ answersAt: Infinity });
  await assert.rejects(waitStarted({ call: stuck.request }, stuck), /never answered hello/);
});

test("no script asks a starting Ardia for hello only once", () => {
  const root = join(dirname(fileURLToPath(import.meta.url)), "..");
  const waits = new Set(["perf/desktop/driver.mjs", "lib/control-start.mjs", "build/linux/reauth-check.mjs", "build/linux/smoke.mjs", "dev/verify-packaged-features.mjs", "dev/film-windows.ps1", "build/windows/peek-clicks.ps1", "build/windows/smoke.ps1"]);
  const asking = readdirSync(root, { recursive: true })
    .filter((path) => /\.(?:mjs|ps1)$/.test(path) && !/\.test\.mjs$|fixtures/.test(path))
    .filter((path) => /"hello",? *(?:@?\{)/.test(readFileSync(join(root, path), "utf8")))
    .map((path) => relative(root, join(root, path)).replaceAll("\\", "/"));
  assert.deepEqual(asking.sort(), [...waits].sort());
});

test("every Windows script waits for the first frame before it opens a tab", () => {
  const folder = join(dirname(fileURLToPath(import.meta.url)), "..");
  const definition = /^function ([\w-]+).*(?:\}|\n[\s\S]*?\n\})$/gm;
  const opensTooEarly = (source) => {
    const main = source.replace(definition, "");
    const openers = ["[\"']new_tab[\"']"];
    for (const opener of openers) {
      for (const [text, name] of source.matchAll(definition)) {
        if (new RegExp(opener).test(text) && !openers.includes(`\\b${name}\\b`)) openers.push(`\\b${name}\\b`);
      }
    }
    const waits = main.search(/\bWait-FirstFrame \$/);
    return !main.includes('. (Join-Path $PSScriptRoot "control-pipe.ps1")') || waits < 0 || waits > main.search(new RegExp(openers.join("|")));
  };
  const early = readdirSync(folder, { recursive: true })
    .filter((name) => name.endsWith(".ps1") && !name.endsWith(".test.ps1"))
    .map((name) => [name, readFileSync(join(folder, name), "utf8")])
    .filter(([, source]) => /["']new_tab["']/.test(source) && opensTooEarly(source))
    .map(([name]) => name.replaceAll("\\", "/"));
  assert.deepEqual(early, ["dev/film-windows.ps1"], "only film-windows.ps1 may still open a tab without waiting; once it waits, drop it from this list");
});

test("the Windows first-frame wait bounds every query and rejects late frames", (t) => {
  const script = fileURLToPath(new URL("../build/windows/first-frame.test.ps1", import.meta.url));
  const result = spawnSync("pwsh", ["-NoProfile", "-File", script], { encoding: "utf8", timeout: 15_000 });
  if (result.error?.code === "ENOENT") return t.skip("needs pwsh");
  assert.ifError(result.error);
  assert.equal(result.status, 0, result.stderr);
});
