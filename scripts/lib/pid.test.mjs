import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";
import { groupAlive, isAlive, processTableHidden, signalable, signalableFrom, signalState, trySignal } from "./pid.mjs";

const repo = join(dirname(fileURLToPath(import.meta.url)), "../..");
const failing = (code) => () => {
  throw Object.assign(new Error(code), { code });
};

test("EPERM from signal 0 means the process exists, ESRCH means it's gone", () => {
  assert.equal(signalState(42, () => true), "running");
  assert.equal(signalState(42, failing("EPERM")), "unsignalable");
  assert.equal(signalState(42, failing("ESRCH")), "gone");
  assert.equal(signalState(42, failing("EINVAL")), "gone");
});

test("isAlive answers for real pids and refuses ones that would signal a group", () => {
  assert.equal(isAlive(process.pid), true);
  assert.equal(isAlive(2 ** 30), false);
  for (const pid of [2 ** 31, 2 ** 32 + process.pid]) assert.equal(isAlive(pid), false, String(pid));
  for (const pid of [0, -1, -process.pid, NaN, 1.5, String(process.pid), null, undefined]) assert.equal(isAlive(pid), false, String(pid));
  for (const pgid of [0, 1, -5, NaN, null, 2 ** 31, 2 ** 32 + process.pid]) assert.equal(groupAlive(pgid), false, String(pgid));
});

function pidStat(pid) {
  if (process.platform === "linux") {
    try {
      const stat = readFileSync(`/proc/${pid}/stat`, "utf8");
      const end = stat.lastIndexOf(") ");
      if (end === -1) return null;
      const fields = stat.slice(end + 2).split(" ");
      return { state: fields[0], pgid: Number(fields[2]) };
    } catch {
      return null;
    }
  }
  const ps = spawnSync("ps", ["-o", "pgid=,stat=", "-p", String(pid)], { encoding: "utf8", timeout: 5000 });
  if (ps.status !== 0) return null;
  const line = ps.stdout.trim();
  if (!line) return null;
  const [pgid, state = ""] = line.split(/\s+/);
  return { state, pgid: Number(pgid) };
}

test("groupAlive counts a group whose only members are exited but unreaped as gone, though signal 0 still finds it", { skip: (process.platform === "win32" && "no process groups on Windows") || (processTableHidden() && "/proc is hidden or in another PID namespace, so groupAlive falls back to signal 0") }, async (t) => {
  const parent = spawn("perl", ["-e", "$| = 1; my $child = fork // die qq(fork: $!\\n); unless ($child) { setpgrp(0, 0); exit 0 } print qq($child\\n); <STDIN>; waitpid $child, 0;"], { stdio: ["pipe", "pipe", "inherit"] });
  t.after(() => parent.stdin.end());
  const zombie = await new Promise((resolve, reject) => {
    let printed = "";
    parent.stdout.on("data", (chunk) => {
      printed += chunk;
      if (printed.includes("\n")) resolve(Number(printed));
    });
    parent.once("error", reject);
    parent.once("exit", (code) => reject(new Error(`perl exited ${code} before printing its child's pid`)));
  });
  for (const end = Date.now() + 5000; Date.now() < end && (signalState(-zombie) === "gone" || groupAlive(zombie)); ) await new Promise((r) => setTimeout(r, 20));
  assert.notEqual(signalState(-zombie), "gone");
  assert.equal(groupAlive(zombie), false);
  const live = spawn(process.execPath, ["-e", "setInterval(() => {}, 1000)"], { stdio: "ignore", detached: true });
  t.after(() => live.kill("SIGKILL"));
  await new Promise((resolve) => live.once("spawn", resolve));
  assert.equal(groupAlive(live.pid), true);
});

test("groupAlive returns true when the process-group leader is a zombie but a child member is still alive in the same group", { skip: process.platform === "win32" && "no process groups on Windows" }, async (t) => {
  const script = [
    "$| = 1;",
    "pipe(my $lr, my $lw) or die qq(pipe l: $!\\n);",
    "pipe(my $gr, my $gw) or die qq(pipe g: $!\\n);",
    "my $leader = fork // die qq(fork leader: $!\\n);",
    "unless ($leader) {",
    "  close $lr; close $gw; close STDIN; close STDOUT;",
    "  setpgrp(0, 0) or die qq(setpgrp leader: $!\\n);",
    "  print $lw qq(ok\\n); close $lw;",
    "  <$gr>; close $gr;",
    "  exit 0;",
    "}",
    "close $lw; close $gr;",
    "my $lok = <$lr>; close $lr;",
    "unless (defined $lok && $lok eq qq(ok\\n)) { close $gw; waitpid $leader, 0; die qq(leader failed\\n); }",
    "pipe(my $mr, my $mw) or die qq(pipe m: $!\\n);",
    "pipe(my $sr, my $sw) or die qq(pipe s: $!\\n);",
    "my $member = fork // die qq(fork member: $!\\n);",
    "unless ($member) {",
    "  close $gw; close $mr; close $sw; close STDIN; close STDOUT;",
    "  setpgrp(0, $leader) or die qq(setpgrp member: $!\\n);",
    "  print $mw qq(ok\\n); close $mw;",
    "  <$sr>; close $sr;",
    "  exit 0;",
    "}",
    "close $mw; close $sr;",
    "my $mok = <$mr>; close $mr;",
    "unless (defined $mok && $mok eq qq(ok\\n)) { close $gw; close $sw; waitpid $member, 0; waitpid $leader, 0; die qq(member failed\\n); }",
    "close $gw;",
    "print qq($leader $member\\n);",
    "my $cmd = <STDIN>;",
    "close $sw;",
    "waitpid $member, 0;",
    "if (defined $cmd) { print qq(reaped\\n); 1 while defined <STDIN>; }",
    "waitpid $leader, 0;",
  ].join(" ");
  const parent = spawn("perl", ["-e", script], { stdio: ["pipe", "pipe", "inherit"] });
  parent.stdin.on("error", () => {});
  t.after(async () => {
    parent.stdin.end();
    if (parent.exitCode === null && parent.signalCode === null) {
      await new Promise((resolve) => {
        const timer = setTimeout(() => {
          if (parent.exitCode === null && parent.signalCode === null) {
            try { parent.kill("SIGKILL"); } catch {}
          }
          resolve();
        }, 5000);
        parent.once("exit", () => {
          clearTimeout(timer);
          resolve();
        });
      });
    }
  });
  const nextLine = (() => {
    let buffer = "";
    let failure = null;
    const queued = [];
    const waiters = [];
    const failAll = (error) => {
      failure ??= error;
      while (waiters.length) waiters.shift().reject(error);
    };
    parent.stdout.on("data", (chunk) => {
      buffer += chunk;
      for (let cut = buffer.indexOf("\n"); cut !== -1; cut = buffer.indexOf("\n")) {
        const line = buffer.slice(0, cut);
        buffer = buffer.slice(cut + 1);
        if (waiters.length) waiters.shift().resolve(line);
        else queued.push(line);
      }
    });
    parent.once("error", failAll);
    parent.once("exit", (code, signal) => failAll(new Error(`perl exited (${code ?? signal}) unexpectedly`)));
    return () => {
      if (queued.length) return Promise.resolve(queued.shift());
      if (failure) return Promise.reject(failure);
      return new Promise((resolve, reject) => waiters.push({ resolve, reject }));
    };
  })();
  const [leader, member] = (await nextLine()).trim().split(/\s+/).map(Number);
  if (processTableHidden()) {
    assert.equal(groupAlive(leader), true);
    return;
  }
  let leaderInfo = null;
  let memberInfo = null;
  for (const end = Date.now() + 5000; Date.now() < end; ) {
    leaderInfo = pidStat(leader);
    memberInfo = pidStat(member);
    if (leaderInfo?.pgid === leader && leaderInfo.state.startsWith("Z") && memberInfo?.pgid === leader && !memberInfo.state.startsWith("Z")) break;
    await new Promise((r) => setTimeout(r, 20));
  }
  assert.equal(leaderInfo?.pgid, leader);
  assert.equal(leaderInfo?.state.startsWith("Z"), true, `expected zombie leader, got ${JSON.stringify(leaderInfo)}`);
  assert.equal(memberInfo?.pgid, leader);
  assert.equal(memberInfo?.state.startsWith("Z"), false, `expected live member, got ${JSON.stringify(memberInfo)}`);
  assert.equal(groupAlive(leader), true);
  parent.stdin.write("stop\n");
  assert.equal((await nextLine()).trim(), "reaped");
  assert.notEqual(signalState(-leader), "gone");
  assert.equal(groupAlive(leader), false);
});

const procStat = (pid, state, pgid, threads = 1, comm = "proc") =>
  `${pid} (${comm}) ${[state, 1, pgid, pgid, 0, -1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 20, 0, threads, 0, 1].join(" ")}`;

function linuxDeps({
  pid = 50,
  selfLink = String(pid),
  status = `Name:\tnode\nNSpid:\t${pid}\n`,
  mountinfo = "25 1 0:21 / /proc rw,nosuid,nodev,noexec,relatime - proc proc rw\n",
  procs = {},
  signal = () => true,
} = {}) {
  return {
    platform: "linux",
    pid,
    signal,
    readdir: (path) => {
      assert.equal(path, "/proc");
      return [...Object.keys(procs), "self"];
    },
    readlink: (path) => {
      assert.equal(path, "/proc/self");
      if (selfLink instanceof Error) throw selfLink;
      return selfLink;
    },
    readFile: (path) => {
      if (path === "/proc/self/mountinfo") return mountinfo;
      if (path === "/proc/self/status") return status;
      const match = /^\/proc\/(\d+)\/stat$/.exec(path);
      if (match && Object.hasOwn(procs, match[1])) return procs[match[1]];
      throw Object.assign(new Error("ENOENT"), { code: "ENOENT" });
    },
  };
}

test("groupAlive treats Linux /proc PID-namespace mismatches and inconclusive tables as alive when signal 0 succeeds", () => {
  const ancestorEmpty = linuxDeps({ pid: 1, selfLink: "4231", status: "NSpid:\t4231\t1\n", procs: {} });
  assert.equal(processTableHidden(ancestorEmpty), true);
  assert.equal(groupAlive(100, ancestorEmpty), true);

  const ancestorCollidingZombie = linuxDeps({
    pid: 1,
    selfLink: "4231",
    status: "NSpid:\t4231\t1\n",
    procs: { 100: procStat(100, "Z", 100, 1) },
  });
  assert.equal(processTableHidden(ancestorCollidingZombie), true);
  assert.equal(groupAlive(100, ancestorCollidingZombie), true);

  const sameNumericPidInAncestor = linuxDeps({
    pid: 50,
    selfLink: "50",
    status: "NSpid:\t50\t50\n",
    procs: { 100: procStat(100, "Z", 100, 1) },
  });
  assert.equal(processTableHidden(sameNumericPidInAncestor), true);
  assert.equal(groupAlive(100, sameNumericPidInAncestor), true);

  const missingNsPid = linuxDeps({
    pid: 50,
    selfLink: "50",
    status: "Name:\tnode\n",
    procs: { 100: procStat(100, "Z", 100, 1) },
  });
  assert.equal(processTableHidden(missingNsPid), true);
  assert.equal(groupAlive(100, missingNsPid), true);

  const unreadableSelfLink = linuxDeps({
    pid: 50,
    selfLink: Object.assign(new Error("ENOENT"), { code: "ENOENT" }),
    procs: { 100: procStat(100, "Z", 100, 1) },
  });
  assert.equal(processTableHidden(unreadableSelfLink), true);
  assert.equal(groupAlive(100, unreadableSelfLink), true);

  const matchingZombie = linuxDeps({
    procs: { 100: procStat(100, "Z", 100, 1, "odd ) name") },
  });
  assert.equal(processTableHidden(matchingZombie), false);
  assert.equal(groupAlive(100, matchingZombie), false);

  const matchingZombieLeaderWithLiveMember = linuxDeps({
    procs: {
      100: procStat(100, "Z", 100, 1),
      101: procStat(101, "S", 100, 1),
    },
  });
  assert.equal(groupAlive(100, matchingZombieLeaderWithLiveMember), true);

  const matchingZombieLeaderWithWorkerThread = linuxDeps({
    procs: { 100: procStat(100, "Z", 100, 2) },
  });
  assert.equal(groupAlive(100, matchingZombieLeaderWithWorkerThread), true);

  const matchingEmptyWhileSignalStillAlive = linuxDeps({ procs: {} });
  assert.equal(groupAlive(100, matchingEmptyWhileSignalStillAlive), true);

  let signalCalls = 0;
  const reapedBetweenProbeAndScan = linuxDeps({
    procs: {},
    signal: () => {
      if (++signalCalls === 1) return true;
      throw Object.assign(new Error("ESRCH"), { code: "ESRCH" });
    },
  });
  assert.equal(groupAlive(100, reapedBetweenProbeAndScan), false);

  const hidepidInvisible = linuxDeps({
    mountinfo: "25 1 0:21 / /proc rw,relatime - proc proc rw,hidepid=invisible\n",
    procs: { 100: procStat(100, "Z", 100, 1) },
  });
  assert.equal(processTableHidden(hidepidInvisible), true);
  assert.equal(groupAlive(100, hidepidInvisible), true);

  const hidepidZero = linuxDeps({
    mountinfo: "25 1 0:21 / /proc rw,relatime - proc proc rw,hidepid=0\n",
    procs: { 100: procStat(100, "Z", 100, 1) },
  });
  assert.equal(processTableHidden(hidepidZero), false);
  assert.equal(groupAlive(100, hidepidZero), false);

  assert.equal(groupAlive(100, { platform: "darwin", signal: () => true, spawn: () => ({ status: 0, stdout: "1 Ss\n" }) }), true);
  assert.equal(groupAlive(100, { platform: "darwin", signal: failing("EPERM"), spawn: () => ({ status: 0, stdout: "1 Ss\n" }) }), true);
  assert.equal(groupAlive(100, { platform: "darwin", signal: () => true, spawn: () => ({ status: 0, stdout: "" }) }), true);
  assert.equal(groupAlive(100, { platform: "darwin", signal: () => true, spawn: () => ({ status: 0, stdout: "100 Z\n" }) }), false);
  assert.equal(groupAlive(100, { platform: "darwin", signal: () => true, spawn: () => ({ status: 0, stdout: "100 Z\n100 S\n" }) }), true);
});

const refusesOurSignals = (pid) => {
  try {
    return !process.kill(pid, 0);
  } catch (error) {
    return error.code === "EPERM";
  }
};
const otherUsersPid = refusesOurSignals(1) ? 1 : null;

test("signalable and signalableFrom trust only a pid this process may signal, so a recycled pid isn't taken for ours", { skip: otherUsersPid === null && "needs a non-root user" }, (t) => {
  assert.equal(signalable(process.pid), true);
  assert.equal(signalable(otherUsersPid), false);
  assert.equal(isAlive(otherUsersPid), true);
  assert.equal(signalable(2 ** 30), false);
  for (const pid of [0, -1, NaN, null]) assert.equal(signalable(pid), false, String(pid));
  const dir = mkdtempSync(join(tmpdir(), "pid-test-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const file = (name, text) => (writeFileSync(join(dir, name), text), join(dir, name));
  assert.equal(signalableFrom(file("own", `${process.pid}\n`)), true);
  assert.equal(signalableFrom(file("other", `${otherUsersPid}\n`)), false);
  assert.equal(signalableFrom(file("junk", "not a pid")), false);
  assert.equal(signalableFrom(file("zero", "0")), false);
  assert.equal(signalableFrom(join(dir, "missing")), false);
});

test("trySignal reports a refused signal instead of throwing", { skip: otherUsersPid === null && "needs a non-root user" }, () => {
  const said = [];
  assert.equal(trySignal(otherUsersPid, "SIGTERM", (text) => said.push(text)), false);
  assert.match(said[0], /couldn't send SIGTERM to pid 1: EPERM/);
  assert.equal(trySignal(process.pid, 0, (text) => said.push(text)), true);
  assert.equal(said.length, 1);
});

test("await refuses a --pid that isn't a positive process id", () => {
  for (const pid of ["Operation not permitted", "0", "-1", "12x", "", "2147483648", "99999999999", "4294967297"]) {
    const result = spawnSync(join(repo, "scripts/agent/await"), ["--timeout", "2", "--every", "0.2", "--pid", pid, "--", "false"], { encoding: "utf8", timeout: 10_000 });
    assert.equal(result.status, 64, `${pid}: ${result.stderr}`);
    assert.match(result.stderr, /--pid needs a positive process id/);
  }
});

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
const sandboxed = (args, timeout = 20_000) => spawnSync("/usr/bin/sandbox-exec", ["-p", PROFILE, ...args], { encoding: "utf8", timeout });
const canSandbox = process.platform === "darwin" && existsSync("/usr/bin/sandbox-exec") && sandboxed(["/usr/bin/true"]).status === 0;

test("inside a macOS sandbox that forbids signals, a live process outside it still reads as alive", { skip: !canSandbox && "needs macOS sandbox-exec outside a sandbox" }, async (t) => {
  const outside = spawn(process.execPath, ["-e", "setInterval(() => {}, 1000)"], { stdio: "ignore" });
  t.after(() => outside.kill("SIGKILL"));
  await new Promise((resolve) => outside.once("spawn", resolve));
  const gone = spawnSync(process.execPath, ["-e", "process.stdout.write(String(process.pid))"], { encoding: "utf8" });
  const deadPid = Number(gone.stdout);

  const raw = sandboxed([process.execPath, "-e", `try { process.kill(${outside.pid}, 0); console.log("ok"); } catch (e) { console.log(e.code); }`]);
  assert.equal(raw.stdout.trim(), "EPERM", raw.stderr);

  const probe = `import(${JSON.stringify(pathToFileURL(join(repo, "scripts/lib/pid.mjs")).href)}).then(({ isAlive }) => console.log(JSON.stringify([isAlive(${outside.pid}), isAlive(${deadPid})])))`;
  const node = sandboxed([process.execPath, "-e", probe]);
  assert.equal(node.stdout.trim(), "[true,false]", node.stderr);

  const await_ = join(repo, "scripts/agent/await");
  const waiting = sandboxed([await_, "--timeout", "2", "--every", "0.2", "--quiet", "--pid", String(outside.pid), "--", "false"]);
  assert.equal(waiting.status, 124, waiting.stderr);
  const died = sandboxed([await_, "--timeout", "5", "--every", "0.2", "--quiet", "--pid", String(deadPid), "--", "false"]);
  assert.equal(died.status, 3, died.stderr);
  assert.match(died.stderr, new RegExp(`pid ${deadPid} exited`));
});

test("Mac scripts find the app's topmost process, not a child that forked without exec", { skip: process.platform === "win32" && "needs fork" }, (t) => {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), "app-pid-")));
  const [app, started] = [join(dir, "Ardia.app"), join(dir, "started")];
  const executable = join(app, "Contents/MacOS/Ardia");
  const pids = () => (readFileSync(started, "utf8").match(/\d+/g) ?? []).map(Number);
  t.after(() => {
    for (const pid of existsSync(started) ? pids().reverse() : []) trySignal(pid, "SIGKILL", () => {});
    rmSync(dir, { recursive: true, force: true });
  });
  mkdirSync(dirname(executable), { recursive: true });
  writeFileSync(executable, 'for _ in {1..64}; do read -r -t 60 _ <>"$HOLD" & done\necho $$ $(jobs -p) >"$STARTED"\nread -r -t 60 _ <>"$HOLD"\n');
  writeFileSync(join(dir, "open"), '#!/usr/bin/env bash\nmkfifo "$HOLD"\n(exec -a "$EXECUTABLE" bash <"$EXECUTABLE" >/dev/null 2>&1) &\nfor _ in {1..400}; do [ -s "$STARTED" ] && exit; sleep 0.05; done\nexit 1\n', { mode: 0o755 });
  const env = { ...process.env, PATH: `${dir}:${process.env.PATH}`, HOLD: join(dir, "hold"), STARTED: started, EXECUTABLE: executable };
  const run = (command, ...args) => {
    const { status, stdout, stderr } = spawnSync(command, args, { encoding: "utf8", env, timeout: 40_000 });
    assert.equal(status, 0, stderr);
    return stdout.trim();
  };
  const find = () => run("bash", "-c", 'set -euo pipefail; . "$1"; pid_of_executable "$2"', "find", join(repo, "scripts/lib/app-pid.sh"), executable);
  assert.equal(find(), "");
  const launched = run("python3", "-B", "-c", "import sys; sys.path.insert(0, sys.argv[1]); import live; print(live.launch(sys.argv[2], {}))", join(repo, "scripts/agent/config_matrix"), app);
  assert.equal(pids().length, 65);
  assert.equal(Number(launched), pids()[0]);
  assert.equal(Number(find()), pids()[0]);
});
