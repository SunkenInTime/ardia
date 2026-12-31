import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { once } from "node:events";
import { closeSync, existsSync, lstatSync, mkdirSync, mkdtempSync, openSync, readdirSync, readFileSync, rmSync, symlinkSync, utimesSync, writeFileSync } from "node:fs";
import { availableParallelism, tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { describe, test } from "node:test";
import { fileURLToPath } from "node:url";
import { endGroup, killGroup } from "../../lib/end-group.mjs";
import { groupAlive } from "../../lib/pid.mjs";

const locked = join(dirname(fileURLToPath(import.meta.url)), "locked");
const canLock = process.platform !== "win32" && spawnSync("bash", ["-c", "command -v lockf || command -v flock"]).status === 0;
const hostCores = canLock ? Number(spawnSync("bash", ["-c", "sysctl -n hw.ncpu 2>/dev/null || nproc"], { encoding: "utf8" }).stdout.trim()) : 0;
const lockToolDir = canLock ? dirname(spawnSync("bash", ["-c", "command -v lockf || command -v flock"], { encoding: "utf8" }).stdout.trim()) : "";
const concurrency = Math.min(4, availableParallelism());
const PROFILE = [
  "(version 1)",
  "(deny default)",
  "(allow process-exec)",
  "(allow process-fork)",
  "(allow file-read*)",
  '(allow file-write-data (literal "/dev/null"))',
  "(allow sysctl-read)",
  "(allow mach-lookup)",
  "(allow signal (target same-sandbox))",
].join("");
const canSandbox = canLock && process.platform === "darwin" && existsSync("/usr/bin/sandbox-exec") && spawnSync("/usr/bin/sandbox-exec", ["-p", PROFILE, "/usr/bin/true"]).status === 0;

function runCmd(command, args, { env, cwd, timeout = 20_000 } = {}) {
  return new Promise((resolve, reject) => {
    const child = spawn(command, args, { env, cwd, stdio: ["ignore", "pipe", "pipe"], detached: true });
    let stdout = "";
    let stderr = "";
    let settled = false;
    const finish = (status, signal) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      resolve({ status, signal, stdout, stderr });
    };
    child.stdout.setEncoding("utf8");
    child.stderr.setEncoding("utf8");
    child.stdout.on("data", (chunk) => (stdout += chunk));
    child.stderr.on("data", (chunk) => (stderr += chunk));
    const timer = setTimeout(async () => {
      await endGroup(child).catch(() => {});
      finish(null, "SIGKILL");
    }, timeout);
    child.once("error", (error) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      reject(error);
    });
    child.once("close", (code, signal) => finish(code, signal));
  });
}

async function until(check, ms, what) {
  const deadline = Date.now() + ms;
  while (Date.now() < deadline) {
    if (await check()) return;
    await new Promise((r) => setTimeout(r, 50));
  }
  throw new Error(`timed out waiting for ${what}`);
}

function lockRoot(t) {
  const root = mkdtempSync(join(tmpdir(), "locked-test-"));
  const before = [];
  t.after(async () => {
    for (const step of before.reverse()) await step();
    rmSync(root, { recursive: true, force: true });
  });
  const env = { ...process.env, AC_LOCK_ROOT: root };
  for (const name of ["AC_LOCKED_HELD", "AC_LOCKED_INNER", "AC_LOCKED_AS", "AC_LOCKED_DEADLINE"]) delete env[name];
  return { root, env, kernel: join(root, "ac-pod.lockf"), cleanup: (step) => before.push(step) };
}

const waitForRelease = `
  exec 3<>"$1" <"$1" 3>&- || exit 1
  echo "$CARGO_BUILD_JOBS $AC_LOCKED_CARGO_SLOT" > "$2" || exit 1
  exec cat
`;

async function hold({ root, env, cleanup }, name, args) {
  const ready = join(root, `${name}.ready`);
  const gate = join(root, `${name}.gate`);
  const fifo = await runCmd("mkfifo", [gate]);
  assert.equal(fifo.status, 0, fifo.stderr);
  const writer = openSync(gate, "r+");
  const holder = spawn(locked, [...args, "--wait", "10", "--", "bash", "-c", waitForRelease, "_", gate, ready], { env, stdio: "ignore", detached: true });
  const exited = new Promise((resolve) => holder.once("close", (code, signal) => resolve(code ?? signal)));
  let released;
  const release = () =>
    (released ??= (async () => {
      closeSync(writer);
      const fallback = setTimeout(() => killGroup(holder.pid), 10_000);
      try {
        return await exited;
      } finally {
        clearTimeout(fallback);
        await endGroup(holder);
      }
    })());
  cleanup(release);
  await once(holder, "spawn");
  await until(() => {
    const status = holder.exitCode ?? holder.signalCode;
    assert.equal(status, null, `${name} exited before taking the lock: ${status}`);
    return existsSync(ready) && lstatSync(ready).size > 0;
  }, 10_000, `${name} to take the lock`);
  return { release, slot: readFileSync(ready, "utf8").trim() };
}

async function holdLock(lock, name = "pod") {
  return (await hold(lock, name, [name])).release;
}

function holdCargoSlot(lock, name, args = []) {
  return hold(lock, name, ["cargo", ...args, "--as", name]);
}

function sleepingHolder(name, env, cleanup) {
  const watch = `
    exec 3<&0
    (read -r _ <&3 || kill -KILL -- "-$$") &
    exec "$@" 3<&- </dev/null
  `;
  const holder = spawn("bash", ["-c", watch, "_", locked, name, "--wait", "10", "--", "sleep", "120"], { env, stdio: ["pipe", "ignore", "ignore"], detached: true });
  cleanup(() => endGroup(holder));
  return holder;
}

async function abandonCommand(holder, holderFile) {
  let record;
  await until(() => {
    if (!existsSync(holderFile)) return false;
    record = /^pid ([1-9]\d*) .*\nkeeper \1 ([1-9]\d*) [1-9]\d*\n$/.exec(readFileSync(holderFile, "utf8"));
    return record;
  }, 10_000, "the holder to record its command and keeper");
  const [, command, inner] = record;
  const ps = await runCmd("ps", ["-o", "pid=,ppid=,pgid=", "-p", `${command},${inner}`]);
  assert.equal(ps.status, 0, `ps failed for holder ${holder.pid}: ${ps.signal ?? ps.status} ${ps.stderr}`);
  const members = ps.stdout.trim().split("\n").map((line) => line.trim().split(/\s+/));
  assert.ok(members.some(([pid, parent, group]) => pid === command && parent === inner && group === String(holder.pid)), ps.stdout);
  assert.ok(members.some(([pid, , group]) => pid === inner && group === String(holder.pid)), ps.stdout);
  process.kill(Number(inner), "SIGSTOP");
  process.kill(Number(command), "SIGKILL");
  return command;
}

function cargoEnv(env) {
  const out = { ...env, AC_CARGO_BUILD_SLOTS: "2", AC_CARGO_CHECK_SLOTS: "1", RUSTC_WRAPPER: "", ARDIA_WARM_SEED: "0", ARDIA_TIDY_TARGET: "0", AC_OWNER_MAC_MARKER: join(tmpdir(), "no-owner-mac-marker-here"), AC_CARGO_CAP_FILE: join(tmpdir(), "no-cargo-cap-here") };
  for (const name of ["AC_LOCKED_CARGO_SLOT", "AC_LOCKED_STARTED", "AC_LOCKED_QUIET_BUSY", "AC_CARGO_FLOOR_GB", "ARDIA_DISK_GUARDED", "CI"]) delete out[name];
  return out;
}

const cores = 12;

function cappedEnv(t, cap) {
  const lock = lockRoot(t);
  const bin = join(lock.root, "twelve-cores");
  mkdirSync(bin);
  writeFileSync(join(bin, "nproc"), `#!/bin/sh\necho ${cores}\n`, { mode: 0o755 });
  writeFileSync(join(bin, "sysctl"), `#!/bin/sh\n[ "$*" = "-n hw.ncpu" ] && echo ${cores} || exec /usr/sbin/sysctl "$@"\n`, { mode: 0o755 });
  const file = join(lock.root, "cargo-cap");
  writeFileSync(file, cap);
  lock.env = { ...cargoEnv(lock.env), AC_CARGO_CAP_FILE: file, PATH: `${bin}:${lock.env.PATH}` };
  delete lock.env.RUST_TEST_THREADS;
  delete lock.env.NEXTEST_TEST_THREADS;
  return lock;
}

async function lanes(env) {
  const who = await runCmd(locked, ["cargo", "--who"], { env, timeout: 20_000 });
  assert.equal(who.status, 0, who.stderr);
  return Object.fromEntries([...who.stdout.matchAll(/^(cargo-\S+)\s+(\d+) jobs/gm)].map(([, slot, jobs]) => [slot, Number(jobs)]));
}

function recordlessDir(root, name, ageSeconds) {
  const dir = join(root, `ac-${name}.lock`);
  mkdirSync(dir);
  const born = Math.floor(Date.now() / 1000) - ageSeconds;
  utimesSync(dir, born, born);
  return dir;
}

describe("locked", { concurrency }, () => {
  test("a holder still gets EOF if the worker closes its gate before the reader starts", { skip: !canLock && "needs lockf or flock" }, async (t) => {
    const { root, env } = lockRoot(t);
    const gate = join(root, "gate");
    const ready = join(root, "ready");
    assert.equal((await runCmd("mkfifo", [gate])).status, 0);
    closeSync(openSync(gate, "r+"));
    const run = await runCmd(locked, ["perflab", "--wait", "10", "--", "bash", "-c", waitForRelease, "_", gate, ready], { env });
    assert.equal(run.status, 0, run.stderr);
    assert.ok(existsSync(ready));
  });

  test("AC_LOCKED_HELD naming a live process that doesn't hold the lock doesn't skip it", { skip: !canLock && "needs lockf or flock" }, async (t) => {
    const lock = lockRoot(t);
    const { root, env, kernel } = lock;
    const release = await holdLock(lock);
    const record = lstatSync(join(root, "ac-pod.held"));
    assert.equal(record.isFile(), true);
    assert.equal(record.mode & 0o777, 0o600);
    assert.equal(record.uid, process.getuid());
    const bystander = spawn(process.execPath, ["-e", "process.stdin.resume()"], { stdio: ["pipe", "ignore", "ignore"] });
    t.after(() => bystander.stdin.end());
    const attempts = await Promise.all(
      [`${bystander.pid} ${kernel}`, `${bystander.pid} ${"0".repeat(32)} ${kernel}`].map((held) =>
        runCmd(locked, ["pod", "--wait", "1", "--", "echo", "RAN"], { env: { ...env, AC_LOCKED_HELD: held }, timeout: 20_000 }),
      ),
    );
    for (const spoofed of attempts) {
      assert.equal(spoofed.stdout.includes("RAN"), false, spoofed.stderr);
      assert.equal(spoofed.status, 75, spoofed.stderr);
    }
    assert.equal(await release(), 0);
    assert.equal(existsSync(join(root, "ac-pod.held")), false, "the holder clears its record when it finishes");
  });

  test("a nested call runs inside the enclosing call's lock", { skip: !canLock && "needs lockf or flock" }, async (t) => {
    const { env } = lockRoot(t);
    const nested = await runCmd(locked, ["pod", "--wait", "10", "--", locked, "pod", "--wait", "1", "--", "echo", "NESTED"], { env, timeout: 30_000 });
    assert.equal(nested.status, 0, nested.stderr);
    assert.match(nested.stdout, /NESTED/);
    assert.match(nested.stderr, /already held by an enclosing call/);
  });

  test("a nested call inside a macOS sandbox, where setuid ps can't run, still runs inside the enclosing lock", { skip: !canSandbox && "needs macOS sandbox-exec outside a sandbox" }, async (t) => {
    const { env } = lockRoot(t);
    assert.notEqual((await runCmd("/usr/bin/sandbox-exec", ["-p", PROFILE, "/bin/ps", "-o", "ppid=", "-p", String(process.pid)])).status, 0, "the profile lets ps run, so this test proves nothing");
    const nested = await runCmd(locked, ["pod", "--wait", "10", "--", "/usr/bin/sandbox-exec", "-p", PROFILE, locked, "pod", "--wait", "2", "--", "echo", "NESTED"], { env, timeout: 30_000 });
    assert.equal(nested.status, 0, nested.stderr);
    assert.match(nested.stdout, /NESTED/);
    assert.match(nested.stderr, /already held by an enclosing call/);
  });

  test("a nested call doesn't trust a lock record that is a symlink", { skip: !canLock && "needs lockf or flock" }, async (t) => {
    const { env } = lockRoot(t);
    const swap = `h="$AC_LOCK_ROOT/ac-pod.held"; cp "$h" "$h.copy"; ln -sf "$h.copy" "$h"; "${locked}" pod --wait 1 -- echo NESTED; echo "nested=$?"`;
    const nested = await runCmd(locked, ["pod", "--wait", "10", "--", "bash", "-c", swap], { env, timeout: 30_000 });
    assert.equal(nested.status, 0, nested.stderr);
    assert.doesNotMatch(nested.stdout, /NESTED/);
    assert.match(nested.stdout, /nested=75/);
  });

  test("a lock record path taken by a directory is left alone, and the nested call takes the lock itself", { skip: !canLock && "needs lockf or flock" }, async (t) => {
    const { root, env } = lockRoot(t);
    mkdirSync(join(root, "ac-pod.held"));
    const nested = await runCmd(locked, ["pod", "--wait", "10", "--", "bash", "-c", `"${locked}" pod --wait 1 -- echo NESTED; echo "nested=$?"`], { env, timeout: 30_000 });
    assert.equal(nested.status, 0, nested.stderr);
    assert.doesNotMatch(nested.stdout, /NESTED/);
    assert.match(nested.stdout, /nested=75/);
    assert.deepEqual(readdirSync(join(root, "ac-pod.held")), []);
    assert.deepEqual(readdirSync(root).filter((name) => name.startsWith("ac-pod.held.")), []);
  });

  test("cargo slots: two builds run at once at half the cores, a third gives up with 75 and names the holders", { skip: !canLock && "needs lockf or flock" }, async (t) => {
    const lock = lockRoot(t);
    lock.env = cargoEnv(lock.env);
    const half = String(Math.max(1, Math.floor(hostCores / 2)));
    const [first, second] = await Promise.all([holdCargoSlot(lock, "one"), holdCargoSlot(lock, "two")]);
    assert.deepEqual([first.slot, second.slot].sort(), [`${half} cargo-build-1`, `${half} cargo-build-2`]);
    const thirdPromise = runCmd(locked, ["cargo", "--wait", "1", "--", "echo", "RAN"], { env: lock.env, timeout: 20_000 });
    const who = await runCmd(locked, ["cargo", "--who"], { env: lock.env, timeout: 20_000 });
    const [third, check] = await Promise.all([
      thirdPromise,
      runCmd(locked, ["cargo", "--check", "--wait", "1", "--", "bash", "-c", 'echo "$AC_LOCKED_CARGO_SLOT"'], { env: lock.env, timeout: 20_000 }),
    ]);
    assert.equal(who.status, 0, who.stderr);
    assert.match(who.stdout, /cargo-build-1 .* by (one|two) /);
    assert.match(who.stdout, /cargo-build-2 .* by (one|two) /);
    assert.match(who.stdout, /cargo-check-1 .* free/);
    assert.equal(third.status, 75, third.stderr);
    assert.equal(third.stdout.includes("RAN"), false);
    assert.match(third.stderr, /by (one|two) /);
    assert.equal(check.status, 0, check.stderr);
    assert.equal(check.stdout.trim(), "cargo-check-1", "a check never queues behind builds");
    assert.equal(await first.release(), 0);
    assert.equal(await second.release(), 0);
  });

  test("cargo slots: a non-interactive shell whose PATH lacks the tool dirs still finds sccache", { skip: !canLock && "needs lockf or flock" }, async (t) => {
    const lock = lockRoot(t);
    const home = join(lock.root, "home");
    const cargoBin = join(home, ".cargo", "bin");
    const onPath = join(lock.root, "on-path");
    mkdirSync(cargoBin, { recursive: true });
    mkdirSync(onPath);
    writeFileSync(join(cargoBin, "sccache"), "#!/bin/bash\n", { mode: 0o755 });
    writeFileSync(join(onPath, "cargo"), "#!/bin/bash\n", { mode: 0o755 });
    const env = { ...cargoEnv(lock.env), HOME: home, PATH: `${onPath}:${lockToolDir}:/usr/bin:/bin:/usr/sbin:/sbin` };
    delete env.RUSTC_WRAPPER;
    const run = await runCmd(locked, ["cargo", "--wait", "5", "--", "/bin/bash", "-c", 'echo "$RUSTC_WRAPPER"; echo "$PATH"'], { env, timeout: 20_000 });
    assert.equal(run.status, 0, run.stderr);
    const [wrapper, path] = run.stdout.trim().split("\n");
    assert.equal(wrapper, join(cargoBin, "sccache"));
    assert.equal(path, env.PATH, "the build keeps the caller's PATH");
  });

  test("cargo slots: a nested call runs straight through, and a command's own exit 75 isn't mistaken for a busy slot", { skip: !canLock && "needs lockf or flock" }, async (t) => {
    const { root, env } = lockRoot(t);
    const started = join(root, "started");
    const nested = await runCmd(locked, ["cargo", "--wait", "5", "--", locked, "cargo", "--wait", "1", "--", "bash", "-c", 'echo "$AC_LOCKED_CARGO_SLOT"; exit 75'], {
      env: { ...cargoEnv(env), AC_LOCKED_STARTED: started },
      timeout: 30_000,
    });
    assert.equal(nested.status, 75, nested.stderr);
    assert.equal(nested.stdout.trim(), "cargo-build-1", "ran once, in the outer call's slot");
    assert.equal(existsSync(started), true, "the caller learns the command started");
  });

  test("cargo slots: a check falls back to a free build slot when the check slot is busy", { skip: !canLock && "needs lockf or flock" }, async (t) => {
    const lock = lockRoot(t);
    lock.env = cargoEnv(lock.env);
    const held = await holdCargoSlot(lock, "checker", ["--check"]);
    assert.match(held.slot, /cargo-check-1$/);
    const second = await runCmd(locked, ["cargo", "--check", "--wait", "1", "--", "bash", "-c", 'echo "$AC_LOCKED_CARGO_SLOT"'], { env: lock.env, timeout: 20_000 });
    assert.equal(second.status, 0, second.stderr);
    assert.equal(second.stdout.trim(), "cargo-build-1");
    assert.equal(await held.release(), 0);
  });

  test("cargo slots: the owner's working Mac gets half the jobs", { skip: !canLock && "needs lockf or flock" }, async (t) => {
    const { root, env } = lockRoot(t);
    const base = cargoEnv(env);
    const show = 'echo "$CARGO_BUILD_JOBS"';
    const marker = join(root, "owner-mac");
    closeSync(openSync(marker, "w"));
    const [plain, owner, who] = await Promise.all([
      runCmd(locked, ["cargo", "--wait", "5", "--", "bash", "-c", show], { env: { ...base, AC_OWNER_MAC_MARKER: join(root, "absent") }, timeout: 20_000 }),
      runCmd(locked, ["cargo", "--wait", "5", "--", "bash", "-c", show], { env: { ...base, AC_OWNER_MAC_MARKER: marker }, timeout: 20_000 }),
      runCmd(locked, ["cargo", "--who"], { env: { ...base, AC_OWNER_MAC_MARKER: marker }, timeout: 20_000 }),
    ]);
    assert.equal(plain.stdout.trim(), String(Math.max(1, Math.floor(hostCores / 2))), plain.stderr);
    assert.equal(owner.stdout.trim(), String(Math.max(1, Math.floor(Math.floor((hostCores + 1) / 2) / 2))), owner.stderr);
    assert.match(who.stdout, /the owner's working Mac: slots use half of them/);
  });

  test("cargo slots: under a machine cap every slot together stays within it, whatever the environment asks for", { skip: !canLock && "needs lockf or flock" }, async (t) => {
    const { env } = cappedEnv(t, "cores 8\nbuild-slots 2\ncheck-slots 1");
    const want = { "cargo-build-1": 3, "cargo-build-2": 3, "cargo-check-1": 2 };
    const [baseLanes, highLanes, lowLanes, zeroLanes, ...capChecks] = await Promise.all([
      lanes(env),
      lanes({ ...env, AC_CARGO_BUILD_SLOTS: "6", AC_CARGO_CHECK_SLOTS: "4" }),
      lanes({ ...env, AC_CARGO_BUILD_SLOTS: "1" }),
      lanes({ ...env, AC_CARGO_BUILD_SLOTS: "01", AC_CARGO_CHECK_SLOTS: "00" }),
      ...[["cores 4", 2], ["cores 5\ncheck-slots 0", 2], ["cores 7\nbuild-slots 3\ncheck-slots 2", 3], ["cores 8\nbuild-slots 2\ncheck-slots 4", 6], ["cores 3", 2]].map(
        async ([cap, slots]) => ({
          cap,
          slots,
          jobs: Object.values(await lanes({ ...cappedEnv(t, cap).env, AC_CARGO_BUILD_SLOTS: "9", AC_CARGO_CHECK_SLOTS: "9" })),
        }),
      ),
    ]);
    assert.deepEqual(baseLanes, want);
    assert.deepEqual(highLanes, want, "more slots than the cap allows are not made");
    assert.deepEqual(lowLanes, { "cargo-build-1": 3, "cargo-check-1": 2 }, "a caller that sees fewer slots gets no bigger share, since others may use the rest");
    assert.deepEqual(zeroLanes, { "cargo-build-1": 3 }, "leading zeros don't make a number bigger");
    for (const { cap, slots, jobs } of capChecks) {
      const total = jobs.reduce((sum, count) => sum + count, 0);
      assert.ok(total <= Number(/cores (\d)/.exec(cap)[1]), `${cap}: ${total}`);
      assert.ok(jobs.length >= slots, cap);
    }
  });

  test("cargo slots: a caller can't raise the cap with any setting", { skip: !canLock && "needs lockf or flock" }, async (t) => {
    const { root, env } = cappedEnv(t, "");
    const cap = join(root, "home", ".config", "ardia", "cargo-cap");
    mkdirSync(dirname(cap), { recursive: true });
    writeFileSync(cap, "cores 1\nbuild-slots 1\ncheck-slots 0\n");
    const asked = { ...env, HOME: join(root, "home"), AC_CARGO_BUILD_SLOTS: "8", AC_CARGO_CHECK_SLOTS: "8", CARGO_BUILD_JOBS: "64", RUST_TEST_THREADS: "64", NEXTEST_TEST_THREADS: "64" };
    assert.deepEqual(await lanes({ ...asked, AC_LOCK_ROOT: "", AC_CARGO_CAP_FILE: join(root, "absent") }), { "cargo-build-1": 1 }, "the cap file moves only for tests, with their own locks");
    delete asked.AC_CARGO_CAP_FILE;
    const run = await runCmd(locked, ["cargo", "--wait", "5", "--", "bash", "-c", 'echo "$CARGO_BUILD_JOBS $RUST_TEST_THREADS $NEXTEST_TEST_THREADS"'], { env: asked, timeout: 20_000 });
    assert.deepEqual([run.status, run.stdout], [0, "1 1 1\n"], run.stderr);
    for (const huge of ["9223372036854775808", "18446744073709551615", "99999999999999999999"]) {
      const over = await runCmd(locked, ["cargo", "--wait", "5", "--", "bash", "-c", 'echo "$RUST_TEST_THREADS $NEXTEST_TEST_THREADS"'], { env: { ...asked, RUST_TEST_THREADS: huge, NEXTEST_TEST_THREADS: huge }, timeout: 20_000 });
      assert.deepEqual([over.status, over.stdout], [0, "1 1\n"], `${huge}: ${over.stderr}`);
    }
  });

  test("cargo slots: a one-slot cap leaves one slot for builds and checks alike", { skip: !canLock && "needs lockf or flock" }, async (t) => {
    const lock = cappedEnv(t, "cores 2\nbuild-slots 1\ncheck-slots 0\n");
    assert.deepEqual(await lanes(lock.env), { "cargo-build-1": 2 });
    const held = await holdCargoSlot(lock, "only");
    const results = await Promise.all(
      [[], ["--check"]].map((args) => runCmd(locked, ["cargo", ...args, "--wait", "1", "--", "echo", "RAN"], { env: lock.env, timeout: 20_000 })),
    );
    for (const second of results) {
      assert.deepEqual([second.status, second.stdout], [75, ""], second.stderr);
    }
    assert.equal(await held.release(), 0);
  });

  test("cargo slots: a capped slot limits test threads to its share, and keeps a caller's lower limit", { skip: !canLock && "needs lockf or flock" }, async (t) => {
    const { env } = cappedEnv(t, "cores 2\nbuild-slots 1\ncheck-slots 0\n");
    const share = "2";
    const threads = async (extra) => {
      const run = await runCmd(locked, ["cargo", "--wait", "5", "--", "bash", "-c", 'echo "$CARGO_BUILD_JOBS ${RUST_TEST_THREADS-unset} ${NEXTEST_TEST_THREADS-unset}"'], { env: { ...env, ...extra }, timeout: 20_000 });
      assert.equal(run.status, 0, run.stderr);
      return run.stdout.trim();
    };
    assert.equal(await threads({}), `${share} ${share} ${share}`);
    assert.equal(await threads({ RUST_TEST_THREADS: "1" }), `${share} 1 ${share}`);
    assert.equal(await threads({ NEXTEST_TEST_THREADS: "1" }), `${share} ${share} 1`);
    assert.equal(await threads({ RUST_TEST_THREADS: "64" }), `${share} ${share} ${share}`);
    assert.match(await threads({ AC_CARGO_CAP_FILE: `${env.AC_CARGO_CAP_FILE}-absent` }), /^\d+ unset unset$/, "a Mac without a cap is left alone");
  });

  test("cargo slots: a capped check that falls back to a build slot gets that slot's thread limit", { skip: !canLock && "needs lockf or flock" }, async (t) => {
    const lock = cappedEnv(t, "cores 8");
    const held = await holdCargoSlot(lock, "checker", ["--check"]);
    assert.equal(held.slot, "2 cargo-check-1");
    const second = await runCmd(locked, ["cargo", "--check", "--wait", "1", "--", "bash", "-c", 'echo "$CARGO_BUILD_JOBS $RUST_TEST_THREADS $NEXTEST_TEST_THREADS"'], { env: lock.env, timeout: 20_000 });
    assert.equal(second.stdout, "3 3 3\n", second.stderr);
    assert.equal(await held.release(), 0);
  });

  test("cargo slots: a cap file that can't be understood stops the command instead of building without a cap", { skip: !canLock && "needs lockf or flock" }, async (t) => {
    const badCaps = ["cores eight", "cores 8 9", "core 8", "build-slots 0", "cores 2\nbuild-slots 2\ncheck-slots 1", "cores 08", "cores 900\nbuild-slots 800"];
    const { root, env } = cappedEnv(t, "");
    mkdirSync(join(root, "folder"));
    symlinkSync(join(root, "absent"), join(root, "dangling"));
    const [capRuns, pathRuns] = await Promise.all([
      Promise.all(badCaps.map(async (cap) => ({ cap, run: await runCmd(locked, ["cargo", "--wait", "1", "--", "echo", "RAN"], { env: cappedEnv(t, cap).env, timeout: 20_000 }) }))),
      Promise.all(["folder", "dangling"].map(async (name) => ({ name, run: await runCmd(locked, ["cargo", "--wait", "1", "--", "echo", "RAN"], { env: { ...env, AC_CARGO_CAP_FILE: join(root, name) }, timeout: 20_000 }) }))),
    ]);
    for (const { cap, run } of capRuns) {
      assert.deepEqual([run.status, run.stdout], [64, ""], cap);
      assert.match(run.stderr, /can't use .*cargo-cap/, cap);
    }
    for (const { name, run } of pathRuns) {
      assert.deepEqual([run.status, run.stdout], [64, ""], name);
    }
  });

  test("a stopped holder exits if its worker disconnects before recovery", { skip: !canLock && "needs lockf or flock" }, async (t) => {
    const { root, env, cleanup } = lockRoot(t);
    const holder = sleepingHolder("perflab", env, cleanup);
    await abandonCommand(holder, join(root, "ac-perflab.holder"));
    holder.stdin.destroy();
    await until(() => !groupAlive(holder.pid), 10_000, "the stopped holder's group to exit on EOF");
  });

  test("a hold whose command is gone is broken by the next caller, not waited out (#5322)", { skip: !canLock && "needs lockf or flock" }, async (t) => {
    const { root, env, cleanup } = lockRoot(t);
    const holderFile = join(root, "ac-perflab.holder");
    const holder = sleepingHolder("perflab", env, cleanup);
    const recorded = await abandonCommand(holder, holderFile);
    const started = Date.now();
    const next = await runCmd(locked, ["perflab", "--wait", "40", "--", "echo", "GOT-IT"], { env: { ...env, AC_LOCKED_SLICE: "1" }, timeout: 60_000 });
    assert.equal(next.status, 0, next.stderr);
    assert.match(next.stdout, /GOT-IT/);
    assert.match(next.stderr, new RegExp(`still held for a command that is gone \\(pid ${recorded}\\)`));
    assert.ok(Date.now() - started < 30_000, `took ${Date.now() - started} ms`);
  });

  test("a busy lock whose command is alive is waited for, never broken", { skip: !canLock && "needs lockf or flock" }, async (t) => {
    const { root, env, cleanup } = lockRoot(t);
    const holderFile = join(root, "ac-perflab.holder");
    sleepingHolder("perflab", env, cleanup);
    await until(() => existsSync(holderFile) && /^pid \d+/.test(readFileSync(holderFile, "utf8")), 10_000, "the holder to record its command");
    const next = await runCmd(locked, ["perflab", "--wait", "3", "--", "echo", "GOT-IT"], { env: { ...env, AC_LOCKED_SLICE: "1" }, timeout: 60_000 });
    assert.equal(next.status, 75, next.stderr);
    assert.doesNotMatch(next.stdout, /GOT-IT/);
  });

  test("a command's own exit 75 isn't mistaken for a busy lock and run again", { skip: !canLock && "needs lockf or flock" }, async (t) => {
    const { root, env } = lockRoot(t);
    const counter = join(root, "runs");
    const result = await runCmd(locked, ["perflab", "--wait", "20", "--", "bash", "-c", `echo x >> "${counter}"; exit 75`], { env, timeout: 60_000 });
    assert.equal(result.status, 75);
    assert.equal(readFileSync(counter, "utf8"), "x\n", "ran once");
  });

  test("a cargo slot held for a command that is gone is broken by the next caller (#5322)", { skip: !canLock && "needs lockf or flock" }, async (t) => {
    const { root, env, cleanup } = lockRoot(t);
    const slotEnv = { ...cargoEnv(env), AC_CARGO_BUILD_SLOTS: "1" };
    const holderFile = join(root, "ac-cargo-build-1.holder");
    const holder = sleepingHolder("cargo", slotEnv, cleanup);
    await abandonCommand(holder, holderFile);
    const next = await runCmd(locked, ["cargo", "--wait", "40", "--", "echo", "GOT-IT"], { env: slotEnv, timeout: 60_000 });
    assert.equal(next.status, 0, next.stderr);
    assert.match(next.stdout, /GOT-IT/);
    assert.match(next.stderr, /cargo-build-1 was still held for a command that is gone/);
  });

  test("--take keeps waiting past one slice for a lock a live command holds", { skip: !canLock && "needs lockf or flock" }, async (t) => {
    const lock = lockRoot(t);
    const { env } = lock;
    const release = await holdLock(lock, "perflab");
    const take = spawn(locked, ["perflab", "--take", "waiter", "--wait", "40"], { env: { ...env, AC_LOCKED_SLICE: "1" }, stdio: ["ignore", "ignore", "pipe"], detached: true });
    const exited = new Promise((resolve) => take.once("close", (code, signal) => resolve(code ?? signal)));
    lock.cleanup(() => endGroup(take));
    let stderr = "";
    take.stderr.on("data", (chunk) => (stderr += chunk));
    const attempts = new Set();
    await until(
      async () => {
        for (const tool of ["lockf", "flock"]) {
          const { stdout } = await runCmd("pgrep", ["-P", String(take.pid), "-x", tool]);
          for (const pid of stdout.split(/\s+/).filter(Boolean)) attempts.add(pid);
        }
        return attempts.size >= 2;
      },
      20_000,
      "the waiter's first slice to time out and a second to start",
    );
    await release();
    assert.equal(await exited, 0, stderr);
    assert.match(stderr, /taken by waiter/);
    await runCmd(locked, ["perflab", "--release", "waiter"], { env, timeout: 20_000 });
  });

  test("AC_LOCKED_SLICE is whole seconds from 1, written without leading zeros", { skip: !canLock && "needs lockf or flock" }, async (t) => {
    const { env } = lockRoot(t);
    const invalid = await Promise.all(
      ["", "0", "00", "08", "1.5", "x"].map(async (slice) => ({
        slice,
        result: await runCmd(locked, ["perflab", "--wait", "1", "--", "true"], { env: { ...env, AC_LOCKED_SLICE: slice }, timeout: 20_000 }),
      })),
    );
    for (const { slice, result } of invalid) {
      assert.equal(result.status, 64, `AC_LOCKED_SLICE=${slice}: ${result.stderr}`);
      assert.match(result.stderr, /AC_LOCKED_SLICE is whole seconds, 1 or more/);
    }
    assert.equal((await runCmd(locked, ["perflab", "--wait", "1", "--", "true"], { env: { ...env, AC_LOCKED_SLICE: "2" }, timeout: 20_000 })).status, 0);
  });

  test("recovery leaves alone a holder that took the lock after the dead one", { skip: !canLock && "needs lockf or flock" }, async (t) => {
    const { root, env, cleanup } = lockRoot(t);
    const holderFile = join(root, "ac-perflab.holder");
    sleepingHolder("perflab", env, cleanup);
    await until(() => existsSync(holderFile) && /^pid \d+/.test(readFileSync(holderFile, "utf8")), 10_000, "the holder to record its command");
    const live = Number(readFileSync(holderFile, "utf8").split(" ")[1]);
    const result = await runCmd(
      "bash",
      ["-c", `sed -n '/^own_record()/p; /^break_hold()/,/^}/p' "$1" > "$3"; . "$3"; break_hold perflab "$2" 999999; echo "rc=$?"`, "_", locked, holderFile, join(root, "functions.sh")],
      { timeout: 20_000 },
    );
    assert.match(result.stdout, /^rc=1$/m, "a keeper line naming another command is not stopped");
    assert.equal((await runCmd("kill", ["-0", String(live)])).status, 0, "the live holder's command still runs");
  });

  test("recovery ignores a holder file it doesn't own or that is a symlink", { skip: !canLock && "needs lockf or flock" }, async (t) => {
    const { root } = lockRoot(t);
    const decoy = spawn("bash", ["-c", "exec -a locked-decoy sleep 60"], { stdio: "ignore" });
    t.after(() => decoy.kill("SIGKILL"));
    await until(async () => /locked-decoy/.test((await runCmd("ps", ["-o", "command=", "-p", String(decoy.pid)])).stdout), 5_000, "the decoy to start");
    const real = join(root, "elsewhere");
    writeFileSync(real, `pid 999999 since 00:00:00 in /: gone\nkeeper 999999 ${decoy.pid} 1\n`);
    const linked = join(root, "ac-perflab.holder");
    symlinkSync(real, linked);
    const result = await runCmd(
      "bash",
      ["-c", `sed -n '/^own_record()/p; /^break_hold()/,/^}/p' "$1" > "$3"; . "$3"; break_hold perflab "$2" 999999; echo "rc=$?"`, "_", locked, linked, join(root, "functions.sh")],
      { timeout: 20_000 },
    );
    assert.match(result.stdout, /^rc=1$/m);
    const state = (await runCmd("ps", ["-o", "stat=", "-p", String(decoy.pid)])).stdout.trim();
    assert.ok(state && !state.startsWith("Z"), `the process the planted record names is untouched (state ${state || "gone"})`);
  });

  test("locked cargo finds Homebrew's keg-only rustup cargo when neither PATH nor ~/.cargo/bin has one", { skip: !canLock && "needs lockf or flock" }, async (t) => {
    const { root, env } = lockRoot(t);
    const home = join(root, "home");
    const brew = join(root, "brew");
    const rustup = join(brew, "opt", "rustup", "bin");
    mkdirSync(home, { recursive: true });
    mkdirSync(rustup, { recursive: true });
    writeFileSync(join(rustup, "cargo"), "#!/bin/bash\necho rustup-cargo\n", { mode: 0o755 });
    const bare = { ...cargoEnv(env), HOME: home, HOMEBREW_PREFIX: brew, PATH: `${lockToolDir}:/usr/bin:/bin:/usr/sbin:/sbin` };
    delete bare.CARGO_HOME;
    const result = await runCmd(locked, ["cargo", "--wait", "5", "--", "bash", "-c", "cargo"], { cwd: root, env: bare, timeout: 20_000 });
    assert.equal(result.status, 0, result.stderr);
    assert.equal(result.stdout.trim(), "rustup-cargo");
  });

  test("an empty lock dir with no holder record, a minute old, is removed and doesn't block the lock (#12140)", { skip: !canLock && "needs lockf or flock" }, async (t) => {
    const { root, env } = lockRoot(t);
    for (const record of [null, "", "garbage\n"]) {
      const dir = recordlessDir(root, "perflab", 120);
      if (record !== null) writeFileSync(join(root, "ac-perflab.holder"), record);
      const result = await runCmd(locked, ["perflab", "--wait", "0", "--", "echo", "GOT-IT"], { env, timeout: 20_000 });
      assert.equal(result.status, 0, `record ${JSON.stringify(record)}: ${result.stderr}`);
      assert.match(result.stdout, /GOT-IT/);
      assert.match(result.stderr, /removed stale .*ac-perflab\.lock: it had no holder record for 1[0-9]{2}s/);
      assert.equal(existsSync(dir), false, "the run cleans up after itself");
      assert.equal(existsSync(join(root, "ac-perflab.holder")), false);
    }
  });

  test("an empty lock dir with no holder record younger than a minute is still being taken, and is waited for", { skip: !canLock && "needs lockf or flock" }, async (t) => {
    const { root, env } = lockRoot(t);
    const dir = recordlessDir(root, "perflab", 30);
    const result = await runCmd(locked, ["perflab", "--wait", "0", "--", "echo", "GOT-IT"], { env, timeout: 20_000 });
    assert.equal(result.status, 75, result.stderr);
    assert.doesNotMatch(result.stdout, /GOT-IT/);
    assert.match(result.stderr, /no holder record; the next caller removes it once it is 60s old/);
    assert.equal(existsSync(dir), true);
  });

  test("an old lock dir with no holder record that has files in it is never removed", { skip: !canLock && "needs lockf or flock" }, async (t) => {
    const { root, env } = lockRoot(t);
    const dir = join(root, "ac-perflab.lock");
    mkdirSync(dir);
    writeFileSync(join(dir, "owner"), "someone\n");
    const born = Math.floor(Date.now() / 1000) - 3600;
    utimesSync(dir, born, born);
    const result = await runCmd(locked, ["perflab", "--wait", "0", "--", "echo", "GOT-IT"], { env, timeout: 20_000 });
    assert.equal(result.status, 75, result.stderr);
    assert.doesNotMatch(result.stdout, /GOT-IT/);
    assert.match(result.stderr, /no holder record and has files in it; if nothing is building, the owner can remove it/);
    assert.doesNotMatch(result.stderr, /the next caller removes it/);
    assert.equal(readFileSync(join(dir, "owner"), "utf8"), "someone\n");
  });

  test("a live holder is never evicted, even when its lock dir is old and its holder record is gone", { skip: !canLock && "needs lockf or flock" }, async (t) => {
    const lock = lockRoot(t);
    const { root, env } = lock;
    const release = await holdLock(lock, "perflab");
    const dir = join(root, "ac-perflab.lock");
    assert.equal(existsSync(dir), true);
    const born = Math.floor(Date.now() / 1000) - 3600;
    utimesSync(dir, born, born);
    rmSync(join(root, "ac-perflab.holder"), { force: true });
    const next = await runCmd(locked, ["perflab", "--wait", "2", "--", "echo", "GOT-IT"], { env: { ...env, AC_LOCKED_SLICE: "1" }, timeout: 30_000 });
    assert.equal(next.status, 75, next.stderr);
    assert.doesNotMatch(next.stdout, /GOT-IT/);
    assert.doesNotMatch(next.stderr, /removed stale/);
    assert.equal(existsSync(dir), true, "the live holder keeps its lock dir");
    assert.equal(await release(), 0);
  });

  test("callers racing for a lock blocked by a stale empty lock dir take it one at a time", { skip: !canLock && "needs lockf or flock" }, async (t) => {
    const { root, env, cleanup } = lockRoot(t);
    recordlessDir(root, "perflab", 120);
    const log = join(root, "log");
    const callers = Array.from({ length: 6 }, (_, i) => {
      const child = spawn(locked, ["perflab", "--wait", "60", "--", "bash", "-c", `echo "in ${i}" >> "${log}"; sleep 0.2; echo "out ${i}" >> "${log}"`], { env: { ...env, AC_LOCKED_SLICE: "1" }, stdio: ["ignore", "ignore", "pipe"], detached: true });
      let stderr = "";
      child.stderr.on("data", (chunk) => (stderr += chunk));
      cleanup(() => endGroup(child));
      return new Promise((resolve) => child.once("close", (code) => resolve({ code, stderr: () => stderr })));
    });
    const results = await Promise.all(callers);
    for (const { code, stderr } of results) assert.equal(code, 0, stderr());
    assert.equal(results.filter(({ stderr }) => /removed stale/.test(stderr())).length, 1, "exactly one caller removes the stale dir");
    const lines = readFileSync(log, "utf8").trim().split("\n");
    assert.equal(lines.length, 12);
    for (let i = 0; i < lines.length; i += 2) {
      const who = lines[i].split(" ")[1];
      assert.deepEqual([lines[i], lines[i + 1]], [`in ${who}`, `out ${who}`], "no two callers ever hold the lock at once");
    }
    assert.equal(existsSync(join(root, "ac-perflab.lock")), false);
  });

  test("a cargo slot blocked by a stale empty lock dir shows up in --who and is taken by the next build (#12140)", { skip: !canLock && "needs lockf or flock" }, async (t) => {
    const { root, env } = lockRoot(t);
    const slotEnv = { ...cargoEnv(env), AC_CARGO_BUILD_SLOTS: "1" };
    recordlessDir(root, "cargo-build-1", 120);
    const who = await runCmd(locked, ["cargo", "--who"], { env: slotEnv, timeout: 20_000 });
    assert.equal(who.status, 0, who.stderr);
    assert.match(who.stdout, /cargo-build-1 .* blocked since .* by .*ac-cargo-build-1\.lock, which has no holder record; the next caller removes it once it is 60s old/);
    assert.doesNotMatch(who.stdout, /cargo-build-1 .* free/);
    const build = await runCmd(locked, ["cargo", "--wait", "0", "--", "bash", "-c", 'echo "$AC_LOCKED_CARGO_SLOT"'], { env: slotEnv, timeout: 20_000 });
    assert.equal(build.status, 0, build.stderr);
    assert.equal(build.stdout.trim(), "cargo-build-1");
    assert.match((await runCmd(locked, ["cargo", "--who"], { env: slotEnv, timeout: 20_000 })).stdout, /cargo-build-1 .* free/);
    writeFileSync(join(recordlessDir(root, "cargo-build-1", 120), "owner"), "someone\n");
    const full = await runCmd(locked, ["cargo", "--who"], { env: slotEnv, timeout: 20_000 });
    assert.match(full.stdout, /cargo-build-1 .* which has no holder record and has files in it; if nothing is building, the owner can remove it/);
    assert.doesNotMatch(full.stdout, /the next caller removes it/);
  });

  test("a holder's cleanup leaves alone the lock dir and record of a caller that took over after it", { skip: !canLock && "needs lockf or flock" }, async (t) => {
    const lock = lockRoot(t);
    const { root } = lock;
    const release = await holdLock(lock, "perflab");
    const dir = join(root, "ac-perflab.lock");
    const holderFile = join(root, "ac-perflab.holder");
    await until(() => existsSync(holderFile) && /^keeper /m.test(readFileSync(holderFile, "utf8")), 10_000, "the holder to record itself");
    rmSync(holderFile);
    rmSync(dir, { recursive: true });
    mkdirSync(dir);
    const successor = `pid ${process.pid} since 00:00:00 in /: successor\nkeeper ${process.pid} ${process.pid} ${process.ppid}\n`;
    writeFileSync(holderFile, successor);
    assert.equal(await release(), 0);
    assert.equal(existsSync(dir), true, "the successor's lock dir is kept");
    assert.equal(readFileSync(holderFile, "utf8"), successor, "the successor's record is kept");
  });

  test("cargo slots: this Mac's build gate is asked once per command, and a command it refuses never starts", { skip: !canLock && "needs lockf or flock" }, async (t) => {
    const { root, env } = lockRoot(t);
    const gate = join(root, "build-gate");
    const asked = join(root, "asked");
    const answer = (code) => writeFileSync(gate, `#!/bin/sh\nheld=free\nfor _ in $(seq 100); do grep -q "^pid" "${root}/ac-$2.holder" 2>/dev/null && held=held && break; sleep 0.05; done\necho "$1 $2 $held $(ps -o pid= -p "$3" >/dev/null && echo alive) [$4][$5][$6]" >>"${asked}"\n[ ${code} = 0 ] || echo "two builds run" >&2\nexit ${code}\n`, { mode: 0o755 });
    const build = (...command) => runCmd(locked, ["cargo", "--wait", "5", "--", ...command], { env: { ...cargoEnv(env), AC_BUILD_GATE: gate }, timeout: 20_000 });
    answer(75);
    const refused = await build("sh", "-c", "echo RAN");
    assert.equal(refused.status, 75);
    assert.equal(refused.stdout, "");
    assert.match(refused.stderr, /two builds run/);
    assert.equal(readFileSync(asked, "utf8"), "enter cargo-build-1 held alive [sh][-c][echo RAN]\n");
    rmSync(asked);
    answer(0);
    const nested = await build("sh", "-c", `echo "$0 $1"; "${locked}" cargo -- echo inner; exit 7`, "two words", "$HOME");
    assert.equal(nested.status, 7, nested.stderr);
    assert.equal(nested.stdout, "two words $HOME\ninner\n");
    assert.equal(readFileSync(asked, "utf8").match(/^enter/gm).length, 1);
    rmSync(gate);
    assert.equal((await build("echo", "RAN")).stdout, "RAN\n");
  });

  test("cargo slots: a build below the disk floor isn't started, and the message says how to get space back", { skip: !canLock && "needs lockf or flock" }, async (t) => {
    const { env } = lockRoot(t);
    const at = (floor, extra = {}) => runCmd(locked, ["cargo", "--", "bash", "-c", 'echo "RAN guarded=${ARDIA_DISK_GUARDED:-no}"; exit 7'], { env: { ...cargoEnv(env), AC_CARGO_FLOOR_GB: floor, ...extra }, timeout: 20_000 });
    const low = await at("99999999");
    assert.equal(low.status, 113, low.stderr);
    assert.equal(low.stdout, "");
    assert.match(low.stderr, /didn't start bash .+ GiB free .+ must leave 99999999\.0 GiB\. scripts\/dev\/agent\/build-folders shows/);
    const outcome = ({ status, stdout }) => [status, stdout.trim()];
    assert.deepEqual(outcome(await at("1")), [7, "RAN guarded=1"]);
    assert.deepEqual(outcome(await at("0")), [7, "RAN guarded=no"]);
    assert.deepEqual(outcome(await at("99999999", { CI: "true" })), [7, "RAN guarded=no"]);
    assert.deepEqual(outcome(await at("99999999", { ARDIA_DISK_GUARDED: "1" })), [7, "RAN guarded=1"], "the warm sync's own guard isn't doubled");
    assert.equal((await at("some")).status, 64);
  });

  test("cargo slots: a build ends with its caller, whether the public pid alone or the whole group is signalled", { skip: !canLock && "needs lockf or flock" }, async (t) => {
    const cases = [
      ["TERM to the public pid", "1", (pid) => process.kill(pid, "SIGTERM"), 143],
      ["INT to the public pid", "1", (pid) => process.kill(pid, "SIGINT"), 130],
      ["TERM to the public pid with no disk floor", "0", (pid) => process.kill(pid, "SIGTERM"), 143],
      ["KILL to the whole group", "1", (pid) => process.kill(-pid, "SIGKILL"), null],
    ];
    await Promise.all(cases.map(async ([how, floor, kill, status]) => {
      const { root, env, cleanup } = lockRoot(t);
      const pidFile = join(root, "build.pid");
      const caller = spawn(locked, ["cargo", "--", "bash", "-c", 'echo $$ >"$0"; while [ $SECONDS -lt 30 ]; do sleep 0.2; done', pidFile], { env: { ...cargoEnv(env), AC_CARGO_FLOOR_GB: floor }, stdio: "ignore", detached: true });
      const ended = new Promise((done) => caller.on("exit", (code) => done(code)));
      cleanup(() => endGroup(caller));
      const holderFile = join(root, "ac-cargo-build-1.holder");
      await until(() => existsSync(pidFile) && readFileSync(pidFile, "utf8").trim() && existsSync(holderFile) && /^keeper/m.test(readFileSync(holderFile, "utf8")), 15_000, "the build to start");
      const build = readFileSync(pidFile, "utf8").trim();
      assert.match(readFileSync(holderFile, "utf8"), /: bash -c echo/, "the holder names the build, not the guard");
      kill(caller.pid);
      assert.equal(await ended, status, how);
      await until(async () => !/^[^Z]/.test((await runCmd("ps", ["-o", "stat=", "-p", build])).stdout.trim()), 15_000, `the build to end after ${how}`);
      if (status !== null) assert.equal(existsSync(holderFile), false, `the slot is free when the call returns after ${how}`);
    }));
  });
});
