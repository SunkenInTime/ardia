import { test } from "node:test";
import assert from "node:assert/strict";

import { Turns, acceptsOutput, adopt, launch } from "../src/session.ts";
import type { Started } from "../src/session.ts";
import { withoutPendingReply } from "../src/runner.ts";

type Deferred<T> = { promise: Promise<T>; resolve: (value: T) => void };

function deferred<T>(): Deferred<T> {
  let resolve: (value: T) => void = () => {};
  const promise = new Promise<T>((done) => {
    resolve = done;
  });
  return { promise, resolve };
}

function steps(storage: Deferred<unknown>, spawn: Deferred<Started>) {
  const spawned: unknown[] = [];
  const killed: number[] = [];
  return {
    spawned,
    killed,
    launch: {
      read: () => storage.promise,
      start: (stored: unknown) => {
        spawned.push(stored);
        return spawn.promise;
      },
      kill: (id: number) => {
        killed.push(id);
      },
    },
  };
}

test("stop while the command is still loading never spawns it", async () => {
  const turns = new Turns();
  const storage = deferred<unknown>();
  const spawn = deferred<Started>();
  const run = steps(storage, spawn);
  const pending = launch(turns, turns.begin(), run.launch);
  turns.cancel();
  storage.resolve(["opencode"]);
  assert.equal(await pending, null);
  assert.deepEqual(run.spawned, []);
  assert.deepEqual(run.killed, []);
});

test("stop while spawn is in flight kills the process it started", async () => {
  const turns = new Turns();
  const storage = deferred<unknown>();
  const spawn = deferred<Started>();
  const run = steps(storage, spawn);
  const pending = launch(turns, turns.begin(), run.launch);
  storage.resolve(["opencode"]);
  await Promise.resolve();
  await Promise.resolve();
  assert.equal(run.spawned.length, 1);
  turns.cancel();
  spawn.resolve({ id: 42 });
  assert.equal(await pending, null);
  assert.deepEqual(run.killed, [42]);
});

test("new chat during a pending send lets the next send run and drops the stale one", async () => {
  const turns = new Turns();
  const staleStorage = deferred<unknown>();
  const staleSpawn = deferred<Started>();
  const stale = steps(staleStorage, staleSpawn);
  const first = launch(turns, turns.begin(), stale.launch);
  staleStorage.resolve(null);
  await Promise.resolve();
  await Promise.resolve();
  turns.cancel();

  const freshStorage = deferred<unknown>();
  const freshSpawn = deferred<Started>();
  const fresh = steps(freshStorage, freshSpawn);
  const token = turns.begin();
  const second = launch(turns, token, fresh.launch);
  freshStorage.resolve(null);
  staleSpawn.resolve({ id: 7 });
  freshSpawn.resolve({ id: 8 });

  assert.equal(await first, null);
  assert.deepEqual(stale.killed, [7]);
  assert.deepEqual(await second, { id: 8 });
  assert.deepEqual(fresh.killed, []);
  assert.ok(turns.live(token));
});

test("a run that wasn't cancelled starts normally", async () => {
  const turns = new Turns();
  const storage = deferred<unknown>();
  const spawn = deferred<Started>();
  const run = steps(storage, spawn);
  const pending = launch(turns, turns.begin(), run.launch);
  storage.resolve(["opencode", "run"]);
  spawn.resolve({ id: 3 });
  assert.deepEqual(await pending, { id: 3 });
  assert.deepEqual(run.spawned, [["opencode", "run"]]);
});

test("stopping drops the empty reply bubble but keeps real answers", () => {
  assert.deepEqual(
    withoutPendingReply([
      { role: "user", text: "hi" },
      { role: "assistant", text: "" },
    ]),
    [{ role: "user", text: "hi" }],
  );
  const answered = [
    { role: "user" as const, text: "hi" },
    { role: "assistant" as const, text: "hello" },
  ];
  assert.deepEqual(withoutPendingReply(answered), answered);
  assert.deepEqual(withoutPendingReply([]), []);
});

test("stopped or cleared runs ignore buffered output from the dying process", () => {
  assert.equal(acceptsOutput({ id: 9, stopped: false }, 9), true);
  assert.equal(acceptsOutput({ id: 9, stopped: true }, 9), false);
  assert.equal(acceptsOutput({ id: 0, stopped: false }, 9), false);
  assert.equal(acceptsOutput({ id: 10, stopped: false }, 9), false);
});

test("a runner that exits before spawn resolves still replays its buffered answer", () => {
  type Out = { id: number; data: string };
  type Done = { id: number; code: number };
  const heard: string[] = [];
  const finished: number[] = [];
  const closed: number[] = [];
  adopt<Out, Done>(
    4,
    [
      { kind: "output", event: { id: 9, data: "someone else" } },
      { kind: "output", event: { id: 4, data: "answer" } },
      { kind: "exit", event: { id: 4, code: 0 } },
    ],
    {
      closeStdin: (id: number) => {
        closed.push(id);
        throw new Error(`there's no running process ${id}`);
      },
      hear: (event) => heard.push(event.data),
      finish: (event) => finished.push(event.code),
    },
  );
  assert.deepEqual(closed, [4]);
  assert.deepEqual(heard, ["answer"]);
  assert.deepEqual(finished, [0]);
});
