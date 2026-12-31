import assert from "node:assert/strict";
import fs from "node:fs";
import { jest } from "bun:test";
import "./libc-loaded.ts";
import { driverOutput, supervise } from "../src/computer/supervise.ts";

const DRAIN_MS = 200;
const [script, result, writing, reader] = process.argv.slice(2) as [string, string, string?, string?];
if (writing !== undefined) {
  const write = driverOutput.write;
  driverOutput.write = (fd, bytes, done) => {
    write(fd, bytes, done);
    if (fd === 1) {
      driverOutput.write = write;
      fs.writeFileSync(writing, "");
    }
  };
}
const env: Record<string, string> = {};
for (const [name, value] of Object.entries(process.env)) if (value !== undefined) env[name] = value;
let pendingDrainTimers = 0;
const ran = await supervise("/bin/sh", ["/bin/sh", script], env, {
  onExit: () => {
    if (reader === undefined) return;
    jest.useFakeTimers();
    if (reader === "close") fs.closeSync(3);
    queueMicrotask(() => {
      jest.advanceTimersByTime(DRAIN_MS - 1);
      pendingDrainTimers = jest.getTimerCount();
      if (reader === "hold") jest.advanceTimersByTime(1);
    });
  },
});
if (reader !== undefined) assert.equal(pendingDrainTimers, 1);
fs.writeFileSync(result, JSON.stringify({ status: ran.status, signal: ran.signal ?? null, stdoutClosed: ran.stdoutClosed }));
process.exit(0);
