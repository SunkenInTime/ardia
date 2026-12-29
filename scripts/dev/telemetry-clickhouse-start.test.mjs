import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { setTimeout as sleep } from "node:timers/promises";

const START = readFileSync(new URL("../../infra/telemetry/clickhouse/start.sh", import.meta.url), "utf8");

const SERVER = `#!/bin/bash
stop() {
  trap '' TERM
  echo stopping >> "$AT/log"
  for _ in $(seq "$STOP_STEPS"); do
    kill -0 "$PPID" 2>/dev/null || { echo "killed while stopping" >> "$AT/log"; exit 9; }
    sleep 0.05
  done
  echo stopped >> "$AT/log"
  exit 0
}
trap stop TERM
echo started >> "$AT/log"
while [ ! -e "$AT/crash" ]; do sleep 0.02; done
exit 3
`;

const CLIENT = `#!/bin/bash
wait_for() { until grep -q "^$1" "$AT/log"; do kill -0 "$PPID" 2>/dev/null || exit 1; sleep 0.02; done; }
echo "query $*" >> "$AT/log"
case "$*" in
  *"SELECT 1"*) wait_for started ;;
  *--multiquery*) cat > /dev/null; exit "$SCHEMA_STATUS" ;;
  *"SELECT DISTINCT table"*) echo "$TABLES" ;;
  *OPTIMIZE*) wait_for stopped; exit 1 ;;
esac
`;

function start(t, { source = START, schemaStatus = 0, tables = "", stopSteps = 10, crashed = false } = {}) {
  const at = mkdtempSync(join(tmpdir(), "clickhouse-start-"));
  const bin = join(at, "bin");
  mkdirSync(bin);
  writeFileSync(join(at, "schema.sql"), "SELECT 1;\n");
  writeFileSync(join(at, "entrypoint.sh"), SERVER, { mode: 0o755 });
  writeFileSync(join(bin, "clickhouse"), CLIENT, { mode: 0o755 });
  if (crashed) writeFileSync(join(at, "crash"), "");
  const script = source.replaceAll("/data/", `${at}/data/`).replaceAll("/etc/ac/schema.sql", `${at}/schema.sql`).replaceAll("/entrypoint.sh", `${at}/entrypoint.sh`);
  const outside = script.replaceAll(at, "").match(/(?<![\w.])\/(?!bin\/bash\b|dev\/null\b|data\/|schema\.sql\b|entrypoint\.sh\b|,)[\w.]+/g);
  assert.equal(outside, null, "the copy under test touches only its own folder");
  writeFileSync(join(at, "start.sh"), script, { mode: 0o755 });
  const child = spawn("/bin/bash", ["--norc", join(at, "start.sh")], {
    detached: true,
    stdio: "ignore",
    env: { PATH: `${bin}:/usr/bin:/bin`, AT: at, SCHEMA_STATUS: String(schemaStatus), TABLES: tables, STOP_STEPS: String(stopSteps), CLICKHOUSE_ADMIN_PASSWORD: "test" },
  });
  let exit;
  const closed = new Promise((resolve) => child.on("close", (code, signal) => resolve((exit = { code, signal }))));
  const clean = async () => {
    try {
      process.kill(-child.pid, "SIGKILL");
    } catch {}
    await closed;
    rmSync(at, { recursive: true, force: true });
  };
  t.after(clean);
  const log = () => (existsSync(join(at, "log")) ? readFileSync(join(at, "log"), "utf8") : "");
  const until = async (what, holds) => {
    const deadline = Date.now() + 10_000;
    while (!holds()) {
      assert.ok(Date.now() < deadline, `${what} within 10 s, exit ${JSON.stringify(exit)}, log:\n${log()}`);
      await sleep(10);
    }
  };
  const children = () => spawnSync("ps", ["-A", "-o", "ppid=,pid="], { encoding: "utf8" }).stdout.split("\n").filter((line) => Number(line.trim().split(/\s+/)[0]) === child.pid).length;
  const group = () => spawnSync("ps", ["-A", "-o", "pgid=,stat=,args="], { encoding: "utf8" }).stdout.split("\n").map((line) => line.trim().split(/\s+/)).filter(([pgid, stat]) => Number(pgid) === child.pid && !stat.startsWith("Z")).map((row) => row.join(" "));
  return {
    child,
    clean,
    log,
    logged: (line) => until(`"${line}" is logged`, () => log().includes(line)),
    serving: () => until("start.sh waits only for the server", () => log().includes("SELECT DISTINCT table") && children() === 1),
    exits: async () => {
      await until("start.sh exits", () => exit);
      return exit;
    },
    serverLeft: async () => {
      const deadline = Date.now() + 200;
      let left = group();
      while (left.length && !left.some((line) => line.includes("entrypoint.sh")) && Date.now() < deadline) {
        await sleep(20);
        left = group();
      }
      return left.some((line) => line.includes("entrypoint.sh"));
    },
    sent: (index) => existsSync(join(at, `sent-${index}`)),
    crash: () => writeFileSync(join(at, "crash"), ""),
  };
}

const lastWord = (log) => log.trim().split("\n").at(-1);

test("SIGTERM lets ClickHouse finish shutting down before the container's first process exits", async (t) => {
  const run = start(t);
  await run.serving();
  run.child.kill("SIGTERM");
  assert.deepEqual(await run.exits(), { code: 0, signal: null });
  assert.equal(lastWord(run.log()), "stopped");
});

test("a second SIGTERM doesn't cut the shutdown short", async (t) => {
  const run = start(t);
  await run.serving();
  run.child.kill("SIGTERM");
  await run.logged("stopping");
  run.child.kill("SIGTERM");
  assert.deepEqual(await run.exits(), { code: 0, signal: null });
  assert.equal(lastWord(run.log()), "stopped");
});

test("SIGTERM during a long OPTIMIZE stops ClickHouse at once", async (t) => {
  const run = start(t, { tables: "otel_logs" });
  await run.logged("OPTIMIZE TABLE telemetry.otel_logs FINAL");
  run.child.kill("SIGTERM");
  assert.deepEqual(await run.exits(), { code: 0, signal: null });
  assert.match(run.log(), /^stopped$/m);
});

test("SIGTERM while a failed schema stops ClickHouse still waits for it", async (t) => {
  const run = start(t, { schemaStatus: 1 });
  await run.logged("stopping");
  run.child.kill("SIGTERM");
  await run.exits();
  assert.equal(lastWord(run.log()), "stopped");
});

function signalPoints(source) {
  const lines = source.split("\n");
  const trap = lines.indexOf("trap stop TERM INT");
  const points = [];
  const handler = [];
  let inside = null;
  let failed = false;
  for (const [index, line] of lines.entries()) {
    const opens = line.match(/^(\w+)\(\) \{$/);
    if (opens) inside = opens[1];
    else if (line === "}") inside = null;
    else if (inside === "stop") handler.push(index);
    else if (inside || !line.trim() || index <= trap) continue;
    else if (line === "fi") failed = false;
    else {
      points.push({ first: index, schemaStatus: failed ? 1 : 0 });
      failed ||= /^if .*; then$/.test(line);
    }
  }
  return { points, handler };
}

const signalledBefore = (source, indexes) =>
  source.split("\n").flatMap((line, index) => (indexes.includes(index) ? [`[ -e "$AT/sent-${index}" ] || { : > "$AT/sent-${index}"; kill -TERM $$; }`, line] : [line])).join("\n");

test("SIGTERM before any statement, alone or with a second one, never ends start.sh before ClickHouse", async (t) => {
  const { points, handler } = signalPoints(START);
  assert.ok(points.length > 12 && points.some(({ schemaStatus }) => schemaStatus) && handler.length > 4, "the script's own statements, its failure branch and its handler are found");
  const schedules = points.flatMap((point) => [null, ...handler].flatMap((second) => [false, true].map((crashed) => ({ ...point, second, crashed }))));
  const total = schedules.length;
  const wrong = [];
  const worker = async () => {
    while (schedules.length && wrong.length < 3) {
      const schedule = schedules.pop();
      const { first, second, schemaStatus, crashed } = schedule;
      const run = start(t, { source: signalledBefore(START, [first, second]), schemaStatus, crashed, stopSteps: 1 });
      const { signal, hung } = await run.exits().catch(() => ({ hung: true }));
      const left = await run.serverLeft();
      if (hung || signal || left || !run.sent(first) || run.log().includes("killed while stopping")) wrong.push(`${JSON.stringify(schedule)}: hung ${hung}, signal ${signal}, server left ${left}, ${run.log()}`);
      await run.clean();
    }
  };
  await Promise.all(Array.from({ length: 4 }, worker));
  t.diagnostic(`${total} schedules`);
  assert.deepEqual(wrong, []);
});

test("a schema that fails stops ClickHouse and fails the deploy", async (t) => {
  const run = start(t, { schemaStatus: 1 });
  assert.deepEqual(await run.exits(), { code: 1, signal: null });
  assert.equal(lastWord(run.log()), "stopped");
});

test("a server that crashes passes its own exit code on", async (t) => {
  const run = start(t);
  await run.serving();
  run.crash();
  assert.deepEqual(await run.exits(), { code: 3, signal: null });
});
