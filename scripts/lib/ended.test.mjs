import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { test } from "node:test";
import { ended } from "./ended.mjs";

const gone = () => { throw Object.assign(new Error("no such process"), { code: "ESRCH" }); };

test("a killed process that is still exiting is waited for", async () => {
  let looks = 0;
  const signal = () => (looks += 1) > 3 && gone();
  assert.equal(await ended(42, { signal, state: () => "R", now: () => 0, wait: () => {} }), true);
  assert.equal(looks, 4);
});

test("a process nobody has reaped yet has ended, and one that keeps running has not", async () => {
  let clock = 0;
  const options = { limit: 100, signal: () => {}, now: () => clock, wait: (ms) => { clock += ms; } };
  assert.equal(await ended(42, { ...options, state: () => "Z+\n" }), true);
  assert.equal(await ended(42, { ...options, state: () => "S\n" }), false);
  assert.equal(await ended(42, { ...options, state: () => "" }), false, "a ps that says nothing proves nothing");
  assert.equal(clock, 200);
});

test("only a real process id is asked about, and any other error is passed on", async () => {
  for (const pid of [Number.NaN, 0, 1, -5]) await assert.rejects(ended(pid), /is not the id of a process/);
  const denied = () => { throw Object.assign(new Error("denied"), { code: "EPERM" }); };
  await assert.rejects(ended(42, { signal: denied }), { code: "EPERM" });
});

test("a real process is running until it is killed", { skip: process.platform === "win32" && "drives sleep" }, async (t) => {
  const child = spawn("sleep", ["600"], { stdio: "ignore" });
  t.after(() => child.kill("SIGKILL"));
  await once(child, "spawn");
  assert.equal(await ended(child.pid, { limit: 0 }), false);
  child.kill("SIGKILL");
  assert.equal(await ended(child.pid), true);
});
