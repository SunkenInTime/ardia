import assert from "node:assert/strict";
import { test } from "node:test";
import { loadInOrder } from "./ordered-loads.ts";

const numbers = (count: number) => Array.from({ length: count }, (_, i) => i);

test("loads a fixed number at once and hands results back in order", async () => {
  let running = 0;
  let most = 0;
  const load = async (n: number) => {
    most = Math.max(most, ++running);
    for (let turns = (n * 7) % 5; turns >= 0; turns--) await Promise.resolve();
    running--;
    return n;
  };
  const seen: number[] = [];
  for await (const n of loadInOrder(numbers(40), 8, load)) seen.push(n);
  assert.deepEqual(seen, numbers(40));
  assert.equal(most, 8);
});

test("stopping early aborts what is still loading and starts nothing more", async () => {
  const started: number[] = [];
  const signals: AbortSignal[] = [];
  const load = async (n: number, signal: AbortSignal) => {
    started.push(n);
    signals.push(signal);
    return n;
  };
  for await (const n of loadInOrder(numbers(40), 4, load)) if (n === 2) break;
  assert.ok(started.length <= 7);
  assert.ok(signals.every((signal) => signal.aborted));
});

test("a failure reaches the reader only when its turn comes", async () => {
  const seen: number[] = [];
  const load = async (n: number) => {
    if (n >= 3) throw new Error(`failed ${n}`);
    return n;
  };
  await assert.rejects(async () => {
    for await (const n of loadInOrder(numbers(10), 6, load)) seen.push(n);
  }, /failed 3/);
  assert.deepEqual(seen, [0, 1, 2]);
});
