import assert from "node:assert/strict";
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import { chmodSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, symlinkSync, utimesSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { homedir, hostname } from "node:os";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import "../../lib/scratch-git.mjs";
import { endCiStatusWatchers, scratchFolder } from "../../lib/ci-status-watchers.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const canLock = process.platform !== "win32" && spawnSync("bash", ["-c", "command -v lockf || command -v flock"]).status === 0;
const scratch = scratchFolder("agent-run-test-");
test.after(async () => {
  await endCiStatusWatchers(scratch);
  rmSync(scratch, { recursive: true, force: true });
});
let ghLog;
let ghLogs = 0;
test.beforeEach(async () => {
  await endCiStatusWatchers(scratch);
  ghLog = join(scratch, `gh-${++ghLogs}.log`);
  writeFileSync(ghLog, "");
});

const repo = join(scratch, "repo");
const origin = join(scratch, "origin.git");
const bin = join(scratch, "bin");
const locks = join(scratch, "locks");
const sshLog = join(scratch, "ssh.log");
const pickLog = join(scratch, "pick.log");
const remotes = join(scratch, "remotes");
const author = ["-c", "user.name=t", "-c", "user.email=t@t"];
const git = (...args) => execFileSync("git", ["-C", repo, ...author, ...args], { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }).trim();

mkdirSync(join(repo, "scripts/dev/agent"), { recursive: true });
mkdirSync(join(repo, "crates", "ui", "src"), { recursive: true });
mkdirSync(bin);
mkdirSync(locks);
for (const name of ["run", "deadline", "locked", "ci-status", "ci-log-digest.mjs", "warm-main", "warm-main-lib.mjs", "build-folders", "build-folders-lib.mjs", "reclaim-lib.mjs", "disk-guard.mjs", "free-space.mjs"]) copyFileSync(join(here, name), join(repo, "scripts/dev/agent", name));
copyFileSync(join(here, "../../check.sh"), join(repo, "scripts/check.sh"));
writeFileSync(join(repo, "scripts/dev/agent", "pick-host"), `#!/bin/bash\necho "$PICK_HOSTS" >> "${pickLog}"\necho "\${FAKE_PICK:-localhost}"\n`);
chmodSync(join(repo, "scripts/dev/agent", "pick-host"), 0o755);
mkdirSync(join(repo, "scripts", "lib"), { recursive: true });
copyFileSync(join(here, "..", "..", "lib", "current-copy.sh"), join(repo, "scripts", "lib", "current-copy.sh"));
copyFileSync(join(here, "..", "..", "lib", "runtime-shaders.sh"), join(repo, "scripts", "lib", "runtime-shaders.sh"));
copyFileSync(join(here, "..", "..", "lib", "rust-format.sh"), join(repo, "scripts", "lib", "rust-format.sh"));
for (const name of ["warm-seed.sh", "worktree-deps.mjs", "worktree-push.mjs", "unique-blocks.py"]) copyFileSync(join(here, "..", "..", "lib", name), join(repo, "scripts", "lib", name));
writeFileSync(join(repo, "Cargo.toml"), "[workspace]\n");
writeFileSync(join(repo, ".gitignore"), "/target\n");
writeFileSync(join(repo, "crates", "ui", "Cargo.toml"), "[package]\n");
writeFileSync(join(repo, "crates", "ui", "src", "lib.rs"), "pub fn ui() {}\n");
execFileSync("git", ["init", "-q", "--bare", "-b", "main", origin]);
git("init", "-q", "-b", "main");
git("add", ".");
git("commit", "-q", "-m", "init");
git("remote", "add", "origin", origin);
git("push", "-q", "-u", "origin", "main");
git("switch", "-q", "-c", "topic");

writeFileSync(
  join(bin, "gh"),
  `#!/bin/bash
echo "$*" >> "$FAKE_GH_CALLS"
if [ -n "$FAKE_GH_SPENT_UNTIL" ] && [ "$(date +%s)" -lt "$(cat "$FAKE_GH_SPENT_UNTIL")" ]; then
  case "$*" in
    "run view "* | "run download "*) echo "HTTP 403: API rate limit exceeded for user ID 1." >&2; exit 1 ;;
    "api rate_limit "*) [ -n "$FAKE_GH_HIDES_RESET" ] || cat "$FAKE_GH_SPENT_UNTIL"; exit 0 ;;
  esac
fi
case "$*" in
  "auth status") echo "API rate limit exceeded for user ID 1." >&2; exit 1 ;;
  "auth token") [ -n "$FAKE_GH_SIGNED_IN" ] ;;
  *dispatches*)
    [ -z "$FAKE_GH_STARTS" ] || date +%s >> "$FAKE_GH_STARTS"
    if [ -n "$FAKE_DISPATCH_STATUS" ]; then
      [ "$FAKE_DISPATCH_STATUS" != offline ] || { echo "connection reset" >&2; exit 1; }
      printf 'HTTP/%s\\r\\nX-Ratelimit-Remaining: 3000\\r\\n\\r\\n' "$FAKE_DISPATCH_STATUS"
      [ "$FAKE_DISPATCH_STATUS" != "2.0 204 No Content" ] || exit 0
      echo '{"message":"dispatch failed"}'
      exit 1
    fi
    if [ -s "$FAKE_GH_LIMITS" ]; then
      if [ -n "$FAKE_RETRY_AFTER" ]; then
        printf 'HTTP/2.0 429 Too Many Requests\\r\\nRetry-After: %s\\r\\n\\r\\n' "$FAKE_RETRY_AFTER"
      else
        printf 'HTTP/2.0 403 Forbidden\\r\\nX-Ratelimit-Remaining: 0\\r\\nX-Ratelimit-Reset: %s\\r\\n\\r\\n{"message":"API rate limit exceeded"}\\n' "$(head -n 1 "$FAKE_GH_LIMITS")"
      fi
      sed -i.old 1d "$FAKE_GH_LIMITS"; echo "gh: API rate limit exceeded" >&2; exit 1
    fi
    printf 'HTTP/2.0 200 OK\\r\\nX-Ratelimit-Remaining: 0\\r\\nX-Ratelimit-Reset: 4102444800\\r\\n\\r\\n'
    echo '{"workflow_run_id": 5150, "html_url": "https://example.invalid/runs/5150"}' ;;
  *"agent-check.yml/runs?event=workflow_dispatch"*) [ -z "$FAKE_LISTED_RUN" ] || echo "$FAKE_LISTED_RUN" ;;
  "api graphql"*) { [ -z "$FAKE_GH_NO_CACHE" ] || [ -e "$FAKE_GH_CACHE_BACK" ]; } && echo '{"data":{"rateLimit":{"cost":1,"remaining":4999},"recent":{"nodes":[]}}}' || exit 1 ;;
  *"actions/runs?status="*) [ -z "$FAKE_GH_NO_CACHE" ] || [ -e "$FAKE_GH_CACHE_BACK" ] || exit 1; echo '{"workflow_runs":[]}' ;;
  *"actions/runs/5150 -i") [ -z "$FAKE_GH_NO_CACHE" ] || [ -e "$FAKE_GH_CACHE_BACK" ] || exit 1; echo '{"id":5150,"path":".github/workflows/agent-check.yml","event":"workflow_dispatch","head_branch":"main","status":"completed","conclusion":"'"$FAKE_GH_CONCLUSION"'"}' ;;
  *"actions/runs/5150 --jq .html_url") echo https://example.invalid/runs/5150 ;;
  *"actions/runs/5150 --jq"*) [ -z "$FAKE_GH_CACHE_BACK" ] || { : > "$FAKE_GH_CACHE_BACK"; echo "in_progress "; exit 0; }; echo "completed $FAKE_GH_CONCLUSION" ;;
  *"actions/runs/5150/jobs"*) ;;
  "run view 5150 --log") [ -f "$FAKE_GH_LOG" ] && cat "$FAKE_GH_LOG" && bash -c "$FAKE_GH_LOG_THEN" >/dev/null ;;
  "run download 5150 "*) [ -f "$FAKE_GH_ARTIFACT" ] || { echo "no valid artifacts found to download" >&2; exit 1; }; cp "$FAKE_GH_ARTIFACT" "\${!#}/artifact.tgz" ;;
  *) exit 1 ;;
esac
`,
);
chmodSync(join(bin, "gh"), 0o755);
writeFileSync(
  join(bin, "ssh"),
  `#!/bin/bash
echo "$*" >> "${sshLog}"
while [ $# -gt 0 ]; do
  case "$1" in
    -G)
      for pair in $FAKE_SSH_HOSTNAMES; do [ "\${pair%%=*}" = "$2" ] && { echo "hostname \${pair#*=}"; exit 0; }; done
      echo "hostname 203.0.113.9"
      exit 0
      ;;
    -o | -p | -l | -i | -F) shift 2 ;;
    -*) shift ;;
    *) break ;;
  esac
done
target=$1
shift
case " $FAKE_SSH_DOWN " in *" $target "*) echo "ssh: connect to host $target port 22: Connection refused" >&2; exit 255 ;; esac
case "$*" in git-*) ;; *) case " $FAKE_SSH_DROP " in *" $target "*) echo "Connection to $target closed by remote host." >&2; exit 255 ;; esac ;; esac
[ -d "${remotes}/$target" ] || { echo "ssh: Could not resolve hostname $target" >&2; exit 255; }
cd "${remotes}/$target" || exit 255
export HOME="${remotes}/$target" PATH="\${FAKE_REMOTE_PATH:+$FAKE_REMOTE_PATH:}$(git --exec-path):$PATH"
case " $FAKE_SSH_CUT_STREAM " in
  *" $target "*)
    if [ "$*" = "bash -s" ]; then
      script=$(cat)
      case $script in *"nohup bash"*) bash -c "$script" >/dev/null 2>&1; exit 255 ;; esac
      exec bash -c "$script"
    fi
    ;;
esac
case " $FAKE_SSH_FINISH_LATE " in
  *" $target "*)
    if [ "$*" = "bash -s" ]; then
      script=$(cat)
      case $script in
        *"nohup bash"*) bash -c "$script"; streamed=$?; : >"$HOME/stream-ended"; exit "$streamed" ;;
        *"keep="*) for _ in $(seq 1 300); do ls .cache/ardia-agent-run/*/status >/dev/null 2>&1 && break; sleep 0.1; done ;;
      esac
      exec bash -c "$script"
    fi
    ;;
esac
exec bash -c "$*"
`,
);
chmodSync(join(bin, "ssh"), 0o755);
writeFileSync(join(bin, "ifconfig"), `#!/bin/sh\nprintf 'lo0: flags=8049<UP,LOOPBACK>\\n\\tinet 127.0.0.1 netmask 0xff000000\\n\\tinet6 ::1 prefixlen 128\\nen0: flags=8863<UP>\\n\\tinet 192.0.2.5 netmask 0xffffff00\\n'\n`);
chmodSync(join(bin, "ifconfig"), 0o755);
writeFileSync(join(bin, "dscacheutil"), `#!/bin/sh\ncase "$5" in *dead*) exec sleep 600 ;; *alias*) echo "name: $5"; echo "ip_address: 192.0.2.5" ;; esac\n`);
chmodSync(join(bin, "dscacheutil"), 0o755);
writeFileSync(join(bin, "pmset"), `#!/bin/sh\necho "Now drawing from '$FAKE_POWER'"\n`);
chmodSync(join(bin, "pmset"), 0o755);

let caches = 0;
function env(extra = {}) {
  const out = { ...process.env, PATH: `${bin}:${process.env.PATH}`, AC_CARGO_FLOOR_GB: "0", AC_LOCK_ROOT: locks, AC_CARGO_BUILD_SLOTS: "1", AC_CARGO_CHECK_SLOTS: "1", AC_CARGO_CAP_FILE: join(scratch, "no-cargo-cap"), RUSTC_WRAPPER: "", ARDIA_WARM_SEED: "0", ARDIA_TIDY_TARGET: "0", FAKE_POWER: "AC Power", AC_RUN_MIN_FREE_GB: "0", AC_RUN_FIRST_POLL: "0", AC_CI_CACHE: join(scratch, `ci-cache-${++caches}`), AC_CI_POLL: "0.05", AC_CI_IDLE_EXIT: "1", AC_OWNER_MAC_MARKER: join(scratch, "no-owner-mac"), AC_RUN_HOSTS: "", FAKE_GH_CALLS: ghLog, ...extra };
  for (const name of ["AC_LOCKED_HELD", "AC_LOCKED_INNER", "AC_LOCKED_AS", "AC_LOCKED_DEADLINE", "AC_LOCKED_CARGO_SLOT", "AC_LOCKED_STARTED", "AC_LOCKED_QUIET_BUSY", "CI", "GPUI_CHECKS_HERE", "ARDIA_AGENT_GUARDS", "AC_RUN_REMOTE_REPO", "PICK_HOSTS", "GIT_SSH_COMMAND", "GIT_SSH"]) {
    if (!(name in extra)) delete out[name];
  }
  return out;
}

const runScript = join(repo, "scripts/dev/agent", "run");

test("a free slot runs the command here with the slot's jobs", { skip: !canLock && "needs lockf or flock" }, () => {
  const result = spawnSync(runScript, ["--wait", "1", "--", "bash", "-c", 'echo "$AC_LOCKED_CARGO_SLOT $CARGO_BUILD_JOBS"; exit 3'], { cwd: repo, env: env(), encoding: "utf8", timeout: 30_000 });
  assert.equal(result.status, 3, result.stderr);
  assert.match(result.stdout, /^cargo-build-1 [0-9]+$/m);
});

test("on battery the command goes to CI: a snapshot of the working tree is pushed, dispatched, recorded and cleaned up", { skip: !canLock && "needs lockf or flock" }, () => {
  writeFileSync(join(repo, "crates", "ui", "src", "lib.rs"), "pub fn ui() {}\npub fn edited() {}\n");
  writeFileSync(join(repo, ".env"), "TOKEN=x\n");
  writeFileSync(join(repo, "notes.txt"), "a new file\n");
  writeFileSync(join(repo, "big.bin"), Buffer.alloc(5 * 1024 * 1024 + 1));
  symlinkSync("/dev/zero", join(repo, "endless"));
  symlinkSync("big.bin", join(repo, "to-big"));
  const head = git("rev-parse", "HEAD");
  const result = spawnSync(runScript, ["--as", "tester", "--", "scripts/check.sh", "--touched", "fmt", "clippy", "test"], {
    cwd: repo,
    env: env({ FAKE_POWER: "Battery Power", FAKE_GH_SIGNED_IN: "1", FAKE_GH_CONCLUSION: "success" }),
    encoding: "utf8",
    timeout: 60_000,
  });
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stderr, /on battery; sending it to CI/);
  assert.match(result.stderr, /left out of the snapshot: \.env/);
  const dispatch = readFileSync(ghLog, "utf8").split("\n").find((line) => line.includes("dispatches"));
  assert.match(dispatch, /-f ref=main/);
  assert.match(dispatch, /inputs\[command\]=scripts\/check\.sh --crates ui fmt clippy test/);
  const sha = dispatch.match(/inputs\[sha\]=([0-9a-f]{40})/)[1];
  assert.notEqual(sha, head, "the uncommitted edit is in the snapshot");
  assert.match(execFileSync("git", ["-C", repo, "show", `${sha}:crates/ui/src/lib.rs`], { encoding: "utf8" }), /edited/);
  assert.throws(() => execFileSync("git", ["-C", repo, "cat-file", "-e", `${sha}:.env`], { stdio: "ignore" }));
  assert.equal(execFileSync("git", ["-C", repo, "show", `${sha}:notes.txt`], { encoding: "utf8" }), "a new file\n");
  assert.match(result.stderr, /big\.bin \(over 5 MB\)/);
  assert.throws(() => execFileSync("git", ["-C", repo, "cat-file", "-e", `${sha}:big.bin`], { stdio: "ignore" }));
  assert.equal(execFileSync("git", ["-C", repo, "show", `${sha}:endless`], { encoding: "utf8" }), "/dev/zero");
  assert.equal(execFileSync("git", ["-C", repo, "show", `${sha}:to-big`], { encoding: "utf8" }), "big.bin");
  assert.equal(git("rev-parse", "HEAD"), head, "HEAD and the index are untouched");
  assert.equal(execFileSync("git", ["-C", origin, "branch", "--list", "agent-check/*"], { encoding: "utf8" }).trim(), "", "the scratch branch is deleted");
  assert.doesNotMatch(readFileSync(ghLog, "utf8"), /actions\/runs\/5150 --jq \.status/, "the wait read the shared CI status cache, not GitHub");
});

function fakeClock() {
  const clockBin = mkdtempSync(join(scratch, "clock-bin-"));
  const now = join(clockBin, "now");
  const began = 1_800_000_000;
  writeFileSync(now, `${began}\n`);
  writeFileSync(join(clockBin, "date"), `#!/bin/bash\n[ "$*" = "+%s" ] && exec cat "${now}"\nexec /bin/date "$@"\n`);
  writeFileSync(join(clockBin, "sleep"), `#!/bin/bash\necho $(($(cat "${now}") + $1)) > "${now}"\n`);
  for (const name of ["date", "sleep"]) chmodSync(join(clockBin, name), 0o755);
  return { began, now, clockBin };
}

test("a rejected dispatch spends no calls or wait time looking for a run that cannot exist", () => {
  for (const status of ["2.0 422 Unprocessable Entity", "1.1 403 Forbidden", "2 429", "2.0 404 Not Found"]) {
    const { began, now, clockBin } = fakeClock();
    const { result, calls } = dispatchOf(["--ci", "--", "true"], { PATH: `${clockBin}:${bin}:${process.env.PATH}`, FAKE_DISPATCH_STATUS: status });
    assert.equal(result.status, 75, result.stderr);
    assert.match(result.stderr, /didn't start: \{"message":"dispatch failed"\}/);
    assert.equal(calls.match(/\/dispatches/g)?.length, 1, status);
    assert.equal(calls.match(/agent-check\.yml\/runs\?/g)?.length ?? 0, 0, status);
    assert.equal(Number(readFileSync(now, "utf8")), began, status);
    assert.equal(git("ls-remote", "origin", "refs/heads/agent-check/*"), "", status);
  }
});

test("a dispatch without a run id still looks it up when GitHub may have started it", () => {
  for (const status of ["2.0 204 No Content", "1.1 502 Bad Gateway", "offline"]) {
    const { result, calls } = dispatchOf(["--ci", "--", "true"], { FAKE_DISPATCH_STATUS: status, FAKE_LISTED_RUN: "5150" });
    assert.equal(result.status, 0, result.stderr);
    assert.equal(calls.match(/agent-check\.yml\/runs\?/g)?.length, 1, status);
  }
});

test("a spent rate limit delays the CI run until it resets, and never past --timeout", () => {
  const [limits, starts] = ["gh-limits", "gh-starts"].map((name) => join(scratch, name));
  const { began, now, clockBin } = fakeClock();
  const start = (resets, options = [], extra = {}) => {
    writeFileSync(limits, resets.map((reset) => `${began + reset}\n`).join(""));
    writeFileSync(starts, "");
    writeFileSync(now, `${began}\n`);
    const result = spawnSync(runScript, ["--ci", ...options, "--", "true"], {
      cwd: repo,
      env: env({ PATH: `${clockBin}:${bin}:${process.env.PATH}`, FAKE_GH_SIGNED_IN: "1", FAKE_GH_CONCLUSION: "success", FAKE_GH_LIMITS: limits, FAKE_GH_STARTS: starts, ...extra }),
      encoding: "utf8",
      timeout: 60_000,
    });
    return { ...result, triedAt: readFileSync(starts, "utf8").trim().split("\n").map((at) => Number(at) - began) };
  };
  const waited = start([20, -3600]);
  assert.equal(waited.status, 0, waited.stderr);
  assert.deepEqual(waited.triedAt, [0, 21, 24], "each try comes after the reset, or after the growing pause when the reset is already past");
  assert.match(waited.stderr, /GitHub's rate limit is used up until \d\d:\d\d; the CI run starts then/);
  const throttled = start([0], [], { FAKE_RETRY_AFTER: "12" });
  assert.equal(throttled.status, 0, throttled.stderr);
  assert.deepEqual(throttled.triedAt, [0, 13]);
  const outlasted = start([7200], ["--timeout", "60"]);
  assert.equal(outlasted.status, 75, outlasted.stderr);
  assert.deepEqual(outlasted.triedAt, [0]);
  assert.match(outlasted.stderr, /didn't start: \{"message":"API rate limit exceeded"\}/);
  assert.doesNotMatch(outlasted.stderr, /X-Ratelimit/i);
  const stuck = start(Array(20).fill(-3600), ["--timeout", "60"]);
  assert.equal(stuck.status, 75, stuck.stderr);
  assert.deepEqual(stuck.triedAt, [0, 2, 5, 10, 19, 36], "a reset that stays in the past ends inside --timeout");
});

test("no script asks GitHub whether gh is signed in, since a spent rate limit answers no", () => {
  const { status, stdout } = spawnSync("git", ["-C", join(here, "..", "..", ".."), "grep", "-l", ["gh", "auth", "status"].join(" "), "--", "scripts", "infra", "engine", "packages", ".agents/skills"], { encoding: "utf8" });
  assert.deepEqual([status, stdout], [1, ""], "use gh auth token, which answers from this machine");
});

test("a failed CI run fails the command", { skip: !canLock && "needs lockf or flock" }, () => {
  const result = spawnSync(runScript, ["--ci", "--", "true"], { cwd: repo, env: env({ FAKE_GH_SIGNED_IN: "1", FAKE_GH_CONCLUSION: "failure" }), encoding: "utf8", timeout: 60_000 });
  assert.equal(result.status, 1, result.stderr);
  assert.match(result.stderr, /CI run failed \(failure\)/);
});

test("a CI run prints its output even when GitHub names no step, and a failed one leads with failures the tail cuts off", { skip: !canLock && "needs lockf or flock" }, () => {
  const log = join(scratch, "ci-log");
  const logs = join(scratch, "tmp-logs");
  mkdirSync(logs);
  const passing = Array.from({ length: 200 }, (_, index) => `test case_${index} ... ok`);
  const output = ["error[raw-state-file-write]: writes a file in place", "\x1b[31mtest closing::keeps_the_page ... FAILED\x1b[0m", ...passing, "##[error]Process completed with exit code 1."];
  const setup = ["##[group]Run actions/checkout", "error: this is the setup's own", "##[group]Run bash", '^[[36;1mexec bash -c "$AGENT_COMMAND"^[[0m', "env:", "  AGENT_COMMAND: cargo test", "##[endgroup]"];
  for (const [step, before, after] of [["Run", setup.slice(2), []], ["UNKNOWN STEP", setup, ["Post job cleanup.", "cleanup noise"]]]) {
    writeFileSync(log, [...before, ...output, ...after].map((line) => `Command\t${step}\t2026-12-25T01:02:03.4567890Z ${line}\n`).join("") + "Delete the scratch branch\tUNKNOWN STEP\t2026-12-25T01:02:03.4567890Z other job\n");
    for (const conclusion of ["failure", "success"]) {
      const result = spawnSync(runScript, ["--ci", "--", "true"], { cwd: repo, env: env({ TMPDIR: logs, FAKE_GH_SIGNED_IN: "1", FAKE_GH_CONCLUSION: conclusion, FAKE_GH_LOG: log }), encoding: "utf8", timeout: 60_000 });
      assert.equal(result.status, conclusion === "success" ? 0 : 1, result.stderr);
      const lines = result.stdout.trimEnd().split("\n");
      if (conclusion === "failure") assert.deepEqual(lines.slice(0, 4), ["== failure lines before the last 120 ==", "1: error[raw-state-file-write]: writes a file in place", "2: test closing::keeps_the_page ... FAILED", "== last 120 lines =="], step);
      assert.deepEqual(lines.slice(-120), output.slice(-120), step);
      assert.equal(lines.length, conclusion === "failure" ? 124 : 120, step);
      const saved = result.stderr.match(/whole output in (\S+)/)[1];
      assert.equal(readFileSync(saved, "utf8"), `${output.join("\n").replace(/\x1b\[\d+m/g, "")}\n`, step);
    }
  }
  const silent = spawnSync(runScript, ["--ci", "--", "true"], { cwd: repo, env: env({ TMPDIR: logs, FAKE_GH_SIGNED_IN: "1", FAKE_GH_CONCLUSION: "failure" }), encoding: "utf8", timeout: 60_000 });
  assert.match(silent.stderr, /GitHub gave no output for this run; try later: gh run view 5150 --log/);
  writeFileSync(log, `Command\tSet up job\t2026-12-25T01:02:03.4567890Z setting up\n`);
  const quiet = spawnSync(runScript, ["--ci", "--", "true"], { cwd: repo, env: env({ TMPDIR: logs, FAKE_GH_SIGNED_IN: "1", FAKE_GH_CONCLUSION: "success", FAKE_GH_LOG: log }), encoding: "utf8", timeout: 60_000 });
  assert.equal(quiet.status, 0, quiet.stderr);
  assert.equal(quiet.stdout, "");
  assert.match(quiet.stderr, /the log holds no output of the command; all GitHub sent is in \S+5150\.log/);
  assert.doesNotMatch(quiet.stderr, /couldn't read the log|GitHub gave no output/);
});

test("a run keeps its own log while another run that reads the same CI run's log comes and goes", { skip: !canLock && "needs lockf or flock" }, () => {
  const [log, logs, other] = ["own-log", "own-logs", "other-run"].map((name) => join(scratch, name));
  mkdirSync(logs);
  writeFileSync(log, ['exec bash -c "$AGENT_COMMAND"', "##[endgroup]", "test the_only_one ... ok"].map((line) => `Command\tRun\t2026-12-25T01:02:03.4567890Z ${line}\n`).join(""));
  const meanwhile = `cd "${repo}" && FAKE_GH_LOG= FAKE_GH_LOG_THEN= "${runScript}" --ci -- true 2> "${other}"`;
  const result = spawnSync(runScript, ["--ci", "--", "true"], { cwd: repo, env: env({ TMPDIR: logs, FAKE_GH_SIGNED_IN: "1", FAKE_GH_CONCLUSION: "success", FAKE_GH_LOG: log, FAKE_GH_LOG_THEN: meanwhile }), encoding: "utf8", timeout: 60_000 });
  assert.match(readFileSync(other, "utf8"), /GitHub gave no output for this run[^]*CI run passed: \S+\n$/, "the other run ended in between");
  assert.equal(result.status, 0, result.stderr);
  assert.equal(result.stdout, "test the_only_one ... ok\n", result.stderr);
  assert.deepEqual(readdirSync(join(logs, "ardia-agent-run-logs")), ["5150.log"]);
});

test("a digest that crashes is tried once more, and never costs the log or blames GitHub", { skip: !canLock && "needs lockf or flock" }, () => {
  const [log, logs, tries] = ["crash-log", "crash-logs", "crash-tries"].map((name) => join(scratch, name));
  const reader = join(repo, "scripts/dev/agent", "ci-log-digest.mjs");
  const real = join(scratch, "real-digest.mjs");
  mkdirSync(logs);
  copyFileSync(reader, real);
  const raw = ['exec bash -c "$AGENT_COMMAND"', "##[endgroup]", "test the_only_one ... ok"].map((line) => `Command\tRun\t2026-12-25T01:02:03.4567890Z ${line}\n`).join("");
  writeFileSync(log, raw);
  const digestCrashing = (times, crash = "kill -BUS $$") => {
    writeFileSync(tries, "");
    writeFileSync(reader, `#!/bin/bash\necho try >> "${tries}"\n[ "$(grep -c "" "${tries}")" -gt ${times} ] || ${crash}\nexec node "${real}" "$@"\n`);
    const result = spawnSync(runScript, ["--ci", "--", "true"], { cwd: repo, env: env({ TMPDIR: logs, FAKE_GH_SIGNED_IN: "1", FAKE_GH_CONCLUSION: "success", FAKE_GH_LOG: log }), encoding: "utf8", timeout: 60_000 });
    assert.equal(result.status, 0, result.stderr);
    assert.match(result.stdout, /the_only_one \.\.\. ok/);
    assert.doesNotMatch(result.stderr, /GitHub gave no output/);
    assert.equal(readFileSync(tries, "utf8"), "try\ntry\n");
    assert.deepEqual(readdirSync(join(logs, "ardia-agent-run-logs")), ["5150.log"]);
    return { ...result, saved: readFileSync(join(logs, "ardia-agent-run-logs", "5150.log"), "utf8") };
  };
  try {
    assert.equal(digestCrashing(1).saved, "test the_only_one ... ok\n");
    const always = digestCrashing(2);
    assert.match(always.stderr, /ci-log-digest\.mjs couldn't read the log \(exit 1(?:35|38)\).*the whole log is in \S+5150\.log/);
    assert.equal(always.saved, raw);
    const threw = digestCrashing(2, `exec node -e 'throw new Error("read-only log")'`);
    assert.match(threw.stderr, /ci-log-digest\.mjs couldn't read the log \(exit 1\)/);
    assert.doesNotMatch(threw.stderr, /holds no output/);
    assert.equal(threw.saved, raw);
    writeFileSync(join(bin, "mv"), `#!/bin/bash\ncase "$*" in *.raw.log*) exit 1 ;; esac\nexec /bin/mv "$@"\n`);
    chmodSync(join(bin, "mv"), 0o755);
    writeFileSync(tries, "");
    const unmoved = spawnSync(runScript, ["--ci", "--", "true"], { cwd: repo, env: env({ TMPDIR: logs, FAKE_GH_SIGNED_IN: "1", FAKE_GH_CONCLUSION: "success", FAKE_GH_LOG: log }), encoding: "utf8", timeout: 60_000 });
    const named = unmoved.stderr.match(/the whole log is in (\S+)/)?.[1];
    assert.match(named ?? unmoved.stderr, /5150\.agent-\d+-\d+\.raw\.log$/);
    assert.equal(readFileSync(named, "utf8"), raw);
  } finally {
    rmSync(join(bin, "mv"), { force: true });
    copyFileSync(real, reader);
  }
});

test("a CI run sends its artifact back when it passes and when it fails, and a failed run still fails", { skip: !canLock && "needs lockf or flock" }, () => {
  const made = join(scratch, "ci-artifact");
  const packed = join(scratch, "ci-artifact.tgz");
  mkdirSync(made);
  for (const [conclusion, status] of [["success", 0], ["failure", 1]]) {
    writeFileSync(join(made, "report.txt"), `${conclusion}\n`);
    execFileSync("tar", ["-czf", packed, "-C", made, "."]);
    const result = spawnSync(runScript, ["--ci", "--artifact", "sent", "--", "true"], { cwd: repo, env: env({ FAKE_GH_SIGNED_IN: "1", FAKE_GH_CONCLUSION: conclusion, FAKE_GH_ARTIFACT: packed }), encoding: "utf8", timeout: 60_000 });
    assert.equal(result.status, status, result.stderr);
    assert.equal(readFileSync(join(repo, "sent", "report.txt"), "utf8"), `${conclusion}\n`);
    assert.match(result.stderr, status ? /CI run failed \(failure\): \S+\n$/ : /CI run passed: \S+\n$/, "the result is the last line");
  }
  const nothing = spawnSync(runScript, ["--ci", "--artifact", "sent", "--", "true"], { cwd: repo, env: env({ FAKE_GH_SIGNED_IN: "1", FAKE_GH_CONCLUSION: "failure" }), encoding: "utf8", timeout: 60_000 });
  assert.equal(nothing.status, 1, nothing.stderr);
  assert.match(nothing.stderr, /the failed run sent no artifact back/);
});

test("a spent rate limit delays a finished run's log and artifact, and a run without its artifact never passes", { skip: !canLock && "needs lockf or flock" }, () => {
  const [made, packed, log, spent] = ["late-artifact", "late-artifact.tgz", "late-log", "gh-spent-until"].map((name) => join(scratch, name));
  const { began, now, clockBin } = fakeClock();
  mkdirSync(made);
  writeFileSync(join(made, "report.txt"), "2 failed\n");
  execFileSync("tar", ["-czf", packed, "-C", made, "."]);
  writeFileSync(log, ['exec bash -c "$AGENT_COMMAND"', "##[endgroup]", "test the_only_one ... ok"].map((line) => `Command\tRun\t2026-12-25T01:02:03.4567890Z ${line}\n`).join(""));
  const finish = (reset, options, extra = {}) => {
    rmSync(join(repo, "late"), { recursive: true, force: true });
    writeFileSync(spent, `${began + reset}\n`);
    writeFileSync(now, `${began}\n`);
    const result = spawnSync(runScript, ["--ci", ...options, "--", "true"], {
      cwd: repo,
      env: env({ PATH: `${clockBin}:${bin}:${process.env.PATH}`, FAKE_GH_SIGNED_IN: "1", FAKE_GH_CONCLUSION: "success", FAKE_GH_LOG: log, FAKE_GH_ARTIFACT: packed, FAKE_GH_SPENT_UNTIL: spent, ...extra }),
      encoding: "utf8",
      timeout: 60_000,
    });
    return { ...result, last: result.stderr.trimEnd().split("\n").at(-1), took: Number(readFileSync(now, "utf8")) - began, report: existsSync(join(repo, "late", "report.txt")) };
  };
  for (const [extra, took] of [[{}, 301], [{ FAKE_GH_HIDES_RESET: "1" }, 423]]) {
    const waited = finish(300, ["--artifact", "late"], extra);
    assert.equal(waited.status, 0, waited.stderr);
    assert.match(waited.stdout, /the_only_one \.\.\. ok/);
    assert.match(waited.stderr, /GitHub's rate limit is used up until \d\d:\d\d; what the run made comes then/);
    assert.match(waited.last, /CI run passed: \S+$/);
    assert.deepEqual([waited.report, waited.took], [true, took]);
  }
  const soon = finish(20, ["--artifact", "late", "--timeout", "50"]);
  assert.deepEqual([soon.status, soon.report, soon.took], [0, true, 21], `a reset inside --timeout is waited for, however soon it is: ${soon.stderr}`);
  const outlasted = finish(7200, ["--artifact", "late", "--timeout", "60"]);
  assert.equal(outlasted.status, 1, outlasted.stderr);
  assert.match(outlasted.stderr, /get it later with: gh run download 5150 -n agent-check-\S+/);
  assert.match(outlasted.last, /the CI run itself passed, but its artifact isn't in place: \S+$/);
  assert.doesNotMatch(outlasted.stderr, /CI run passed/);
  assert.deepEqual([outlasted.report, outlasted.took], [false, 0], "it never waits past --timeout");
  const unseen = finish(7200, ["--timeout", "60"]);
  assert.equal(unseen.status, 0, unseen.stderr);
  assert.match(unseen.last, /CI run passed, but its output didn't come back: \S+$/);
  const lost = finish(0, ["--artifact", "late"], { FAKE_GH_ARTIFACT: "" });
  assert.equal(lost.status, 1, lost.stderr);
  assert.match(lost.stderr, /GitHub has no artifact of this run/);
  assert.match(lost.last, /the CI run itself passed, but its artifact isn't in place: \S+$/);
});

test("--host fails when what the command made can't be copied back", { skip: !canLock && "needs lockf or flock" }, () => {
  const home = remoteMac("mini9");
  const noCopy = join(scratch, "no-copy-bin");
  mkdirSync(noCopy);
  writeFileSync(join(noCopy, "rsync"), "#!/bin/sh\nexit 12\n");
  chmodSync(join(noCopy, "rsync"), 0o755);
  for (const [exit, status] of [[0, 1], [4, 4]]) {
    const result = spawnSync(runScript, ["--host", "mini9", "--artifact", "made", "--", "bash", "-c", `mkdir -p made; echo built > made/out.txt; exit ${exit}`], { cwd: repo, env: env({ PATH: `${noCopy}:${bin}:${process.env.PATH}` }), encoding: "utf8", timeout: 60_000 });
    assert.equal(result.status, status, result.stderr);
    assert.match(result.stderr, /couldn't copy the artifact back; it is in mini9:\S+\/artifact\/made/);
  }
  rmSync(join(home, ".cache", "ardia-agent-run"), { recursive: true, force: true });
  execFileSync("git", ["-C", join(home, "ardia"), "worktree", "prune"]);
});

test("when the shared CI status cache can't answer, the wait asks GitHub itself", { skip: !canLock && "needs lockf or flock" }, () => {
  const before = readFileSync(ghLog, "utf8").length;
  const result = spawnSync(runScript, ["--ci", "--", "true"], { cwd: repo, env: env({ FAKE_GH_SIGNED_IN: "1", FAKE_GH_CONCLUSION: "success", FAKE_GH_NO_CACHE: "1", AC_CI_CACHE: join(scratch, "ci-cache-down") }), encoding: "utf8", timeout: 60_000 });
  assert.equal(result.status, 0, result.stderr);
  assert.match(readFileSync(ghLog, "utf8").slice(before), /actions\/runs\/5150 --jq \.status/);
});

test("after asking GitHub once for a cache that can't answer, the wait goes back to the cache", { skip: !canLock && "needs lockf or flock" }, () => {
  const before = existsSync(ghLog) ? readFileSync(ghLog, "utf8").length : 0;
  const result = spawnSync(runScript, ["--ci", "--", "true"], { cwd: repo, env: env({ FAKE_GH_SIGNED_IN: "1", FAKE_GH_CONCLUSION: "success", FAKE_GH_NO_CACHE: "1", FAKE_GH_CACHE_BACK: join(scratch, "cache-back"), AC_CI_CACHE: join(scratch, "ci-cache-back"), AC_CI_POLL: "0.2" }), encoding: "utf8", timeout: 60_000 });
  assert.equal(result.status, 0, result.stderr);
  const own = readFileSync(ghLog, "utf8").slice(before).split("\n").filter((line) => /actions\/runs\/5150 --jq \.status/.test(line));
  assert.equal(own.length, 1, own.join("\n"));
});

test("with every slot busy and no gh sign-in it waits for a slot here instead", { skip: !canLock && "needs lockf or flock" }, async () => {
  const gate = join(scratch, "gate");
  const ready = join(scratch, "ready");
  const holder = spawn(join(repo, "scripts/dev/agent", "locked"), ["cargo", "--wait", "10", "--", "bash", "-c", `touch "${ready}"; sleep 3`], { env: env(), stdio: "ignore" });
  const exited = new Promise((resolve) => holder.once("exit", resolve));
  const deadline = Date.now() + 10_000;
  while (!existsSync(ready) && Date.now() < deadline) await new Promise((r) => setTimeout(r, 50));
  assert.equal(existsSync(ready), true);
  const result = spawnSync(runScript, ["--wait", "1", "--", "echo", "RAN"], { cwd: repo, env: env(), encoding: "utf8", timeout: 60_000 });
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stderr, /gh isn't signed in here, so CI can't take it; waiting for a slot here instead/);
  assert.doesNotMatch(result.stderr, /left out of the snapshot/, "with no other Mac to try it waits before taking a snapshot");
  assert.match(result.stdout, /RAN/);
  await exited;
  void gate;
});

function remoteMac(name) {
  const home = join(remotes, name);
  if (!existsSync(join(home, "ardia"))) {
    mkdirSync(home, { recursive: true });
    execFileSync("git", ["clone", "-q", origin, join(home, "ardia")]);
  }
  return home;
}
const logTail = (path, before) => (existsSync(path) ? readFileSync(path, "utf8").slice(before) : "");
const logSize = (path) => (existsSync(path) ? readFileSync(path, "utf8").length : 0);
function remoteLeftovers(home) {
  const checkout = join(home, "ardia");
  return {
    worktrees: execFileSync("git", ["-C", checkout, "worktree", "list", "--porcelain"], { encoding: "utf8" }).split("\n").filter((line) => line.startsWith("worktree ")).length,
    refs: execFileSync("git", ["-C", checkout, "for-each-ref", "refs/agent-check"], { encoding: "utf8" }).trim(),
    runs: existsSync(join(home, ".cache", "ardia-agent-run")) ? execFileSync("ls", ["-A", join(home, ".cache", "ardia-agent-run")], { encoding: "utf8" }).trim() : "",
  };
}

test("--host runs the working tree's snapshot on that Mac over SSH, streams its output, copies the artifact back and cleans up", { skip: !canLock && "needs lockf or flock" }, (t) => {
  const home = remoteMac("mini9");
  const checkout = join(home, "ardia");
  const stale = join(home, ".cache", "ardia-agent-run", "old-1000000000-1");
  execFileSync("git", ["-C", checkout, "update-ref", "refs/agent-check/old-1000000000-1", "HEAD"]);
  mkdirSync(stale, { recursive: true });
  execFileSync("git", ["-C", checkout, "worktree", "add", "-q", "--detach", join(stale, "tree"), "HEAD"]);
  utimesSync(stale, new Date(1e12), new Date(1e12));
  const elsewhere = join(scratch, "unmounted-volume-worktree");
  execFileSync("git", ["-C", checkout, "worktree", "add", "-q", "--detach", elsewhere, "HEAD"]);
  t.after(() => execFileSync("git", ["-C", checkout, "worktree", "prune"]));
  rmSync(elsewhere, { recursive: true, force: true });
  writeFileSync(join(repo, "notes.txt"), "edited for the remote run\n");
  rmSync(join(repo, "made"), { recursive: true, force: true });
  const ghBefore = logSize(ghLog);
  const head = git("rev-parse", "HEAD");
  const script = 'cat notes.txt; echo "slot $AC_LOCKED_CARGO_SLOT target $CARGO_TARGET_DIR here $GPUI_CHECKS_HERE"; echo "to stderr" >&2; mkdir -p made/deep; echo built > made/deep/out.txt; exit 4';
  const result = spawnSync(runScript, ["--host", "mini9", "--as", "tester", "--artifact", "made/", "--", "bash", "-c", script], { cwd: repo, env: env(), encoding: "utf8", timeout: 60_000 });
  assert.equal(result.status, 4, result.stderr);
  assert.match(result.stdout, /^edited for the remote run$/m, "the uncommitted edit reached the other Mac");
  assert.match(result.stdout, new RegExp(`^slot cargo-build-1 target ${join(home, "ardia", "target", "agent-run-cargo-build-1")} here 1$`, "m"), "one build folder per cargo slot, and check.sh runs in place");
  assert.match(result.stderr, /^to stderr$/m);
  assert.match(result.stderr, /running it on mini9 \(commit [0-9a-f]{12}, bash -c /);
  assert.equal(readFileSync(join(repo, "made", "deep", "out.txt"), "utf8"), "built\n", "the artifact came back even though the command failed");
  assert.equal(logTail(ghLog, ghBefore), "", "no GitHub calls");
  assert.equal(execFileSync("git", ["-C", origin, "for-each-ref", "refs/heads/agent-check", "refs/agent-check"], { encoding: "utf8" }).trim(), "", "nothing went to origin");
  assert.deepEqual(remoteLeftovers(home), { worktrees: 2, refs: "", runs: "" }, "a stale run is swept with its worktree");
  assert.match(execFileSync("git", ["-C", checkout, "worktree", "list"], { encoding: "utf8" }), /unmounted-volume-worktree/, "someone else's worktree on a missing volume is left alone");
  assert.equal(git("rev-parse", "HEAD"), head);
});

test("--fail-on-revert runs both halves on another Mac with --host, and leaves nothing there", { skip: !canLock && "needs lockf or flock" }, () => {
  const home = remoteMac("mini9");
  const [check, fixed] = [join(repo, "scripts/dev/agent", "revert-check"), join(repo, "scripts/check.sh")];
  const before = readFileSync(fixed);
  copyFileSync(join(here, "revert-check"), check);
  writeFileSync(fixed, `${before}THE_FIX=1\n`);
  const proven = (command) => spawnSync(runScript, ["--host", "mini9", "--fail-on-revert", "scripts", "--", "bash", "-c", command], { cwd: repo, env: env(), encoding: "utf8", timeout: 60_000 });
  try {
    git("add", "scripts/dev/agent/revert-check");
    git("commit", "-q", "-m", "check", "scripts/dev/agent/revert-check");
    git("push", "-q", "origin", "HEAD:main");
    const good = proven("grep -q THE_FIX scripts/check.s?");
    assert.equal(good.status, 0, good.stderr);
    assert.match(good.stdout, /0\t1\tscripts\/check\.sh\n[\s\S]*fail-on-revert: PROVEN/);
    const useless = proven("true");
    assert.equal(useless.status, 1, useless.stderr);
    assert.match(useless.stdout, /NOT PROVEN: the command still passes without the fix/);
  } finally {
    writeFileSync(fixed, before);
  }
  assert.deepEqual(remoteLeftovers(home), { worktrees: 1, refs: "", runs: "" });
});

test("--host reports a Mac it can't reach and never falls back to CI", { skip: !canLock && "needs lockf or flock" }, () => {
  const ghBefore = logSize(ghLog);
  const result = spawnSync(runScript, ["--host", "mini9", "--", "echo", "never"], { cwd: repo, env: env({ FAKE_SSH_DOWN: "mini9", FAKE_GH_SIGNED_IN: "1" }), encoding: "utf8", timeout: 60_000 });
  assert.equal(result.status, 75, result.stderr);
  assert.match(result.stderr, /couldn't push the snapshot to mini9:ardia \(.*Connection refused/);
  assert.doesNotMatch(result.stdout, /never/);
  assert.equal(logTail(ghLog, ghBefore), "");
});

test("a Mac whose build gate refuses gets nothing copied: --host says why, an auto run goes to CI, and whoever it lets in still runs", { skip: !canLock && "needs lockf or flock" }, () => {
  const home = remoteMac("mini9");
  const gate = join(home, ".config", "ardia", "build-gate");
  const asked = join(home, "asked");
  mkdirSync(dirname(gate), { recursive: true });
  const answer = (body) => writeFileSync(gate, `#!/bin/sh\n[ "$1" = ask ] || exit 0\necho "$*" >>"${asked}"\n${body}\n`, { mode: 0o755 });
  const start = (args, extra = {}) => spawnSync(runScript, args, { cwd: repo, env: env(extra), encoding: "utf8", timeout: 60_000 });
  const uploads = (from) => logTail(sshLog, from).match(/git-receive-pack/g)?.length ?? 0;
  try {
    answer('[ "$2" = "a holder with a long name, 1" ] || { echo "held by holder until 19:55 (a measurement)"; exit 75; }');
    let sshBefore = logSize(sshLog);
    const refused = start(["--host", "mini9", "--as", "someone else; echo $HOME", "--", "echo", "NEVER"]);
    assert.equal(refused.status, 75, refused.stderr);
    assert.match(refused.stderr, /mini9 takes no new runs now, and nothing was copied there: held by holder until 19:55 \(a measurement\)/);
    assert.doesNotMatch(refused.stdout, /NEVER/);
    assert.equal(uploads(sshBefore), 0);
    assert.equal(readFileSync(asked, "utf8"), "ask someone else; echo $HOME\n", "the name arrives whole, as the build gives it to the slot");
    assert.deepEqual(remoteLeftovers(home), { worktrees: 1, refs: "", runs: "" });

    sshBefore = logSize(sshLog);
    const auto = start(["--", "echo", "NEVER"], { FAKE_POWER: "Battery Power", FAKE_GH_SIGNED_IN: "1", FAKE_GH_CONCLUSION: "success", AC_RUN_HOSTS: "mini9", FAKE_PICK: "mini9" });
    assert.equal(auto.status, 0, auto.stderr);
    assert.match(auto.stderr, /held by holder until 19:55 \(a measurement\); sending it to CI/);
    assert.equal(uploads(sshBefore), 0);

    const holder = start(["--host", "mini9", "--as", "a holder with a long name, 1", "--", "echo", "RAN"]);
    assert.equal(holder.status, 0, holder.stderr);
    assert.match(holder.stdout, /RAN/);
    answer("echo unknown command; exit 64");
    assert.match(start(["--host", "mini9", "--", "echo", "RAN"]).stdout, /RAN/, "only 75 is a refusal, so a gate that doesn't know the question changes nothing");
  } finally {
    rmSync(gate, { force: true });
    rmSync(asked, { force: true });
  }
});

test("--host says so when it loses touch with the Mac after the push", { skip: !canLock && "needs lockf or flock" }, () => {
  remoteMac("mini9");
  const result = spawnSync(runScript, ["--host", "mini9", "--", "echo", "never"], { cwd: repo, env: env({ FAKE_SSH_DROP: "mini9" }), encoding: "utf8", timeout: 60_000 });
  assert.equal(result.status, 75, result.stderr);
  assert.match(result.stderr, /lost touch with mini9; if the command started it keeps going there/);
  const leftover = execFileSync("git", ["-C", join(remotes, "mini9", "ardia"), "for-each-ref", "--format=%(refname)", "refs/agent-check"], { encoding: "utf8" }).trim();
  assert.match(leftover, /^refs\/agent-check\/agent-[0-9]+-[0-9]+$/, "the pushed ref stays until a later run sweeps it after a day");
  execFileSync("git", ["-C", join(remotes, "mini9", "ardia"), "update-ref", "-d", leftover]);
});

test("stopping a --host run stops the command on that Mac, even right as it starts, and it still cleans up", { skip: !canLock && "needs lockf or flock" }, async () => {
  const home = remoteMac("mini9");
  for (const [label, ready] of [
    ["once the command runs", (stdout) => stdout.includes("LONG-RUN-STARTED")],
    ["right after the push", (stdout, stderr) => stderr.includes("running it on mini9")],
  ]) {
    const marker = join(scratch, "remote-stopped");
    rmSync(marker, { force: true });
    const child = spawn(runScript, ["--host", "mini9", "--", "bash", "-c", `trap 'touch "${marker}"; exit 143' TERM; echo LONG-RUN-STARTED; sleep 30 & wait`], { cwd: repo, env: env(), stdio: ["ignore", "pipe", "pipe"] });
    let stdout = "";
    let stderr = "";
    child.stdout.on("data", (chunk) => (stdout += chunk));
    child.stderr.on("data", (chunk) => (stderr += chunk));
    const closed = new Promise((resolve) => child.once("close", (code) => resolve(code)));
    const started = Date.now();
    while (!ready(stdout, stderr) && Date.now() - started < 20_000) await new Promise((r) => setTimeout(r, 20));
    assert.equal(ready(stdout, stderr), true, `${label}: ${stderr}`);
    child.kill("SIGTERM");
    assert.equal(await closed, 143, `${label}: ${stderr}`);
    assert.match(stderr, /stopping it on mini9/, label);
    if (label === "once the command runs") assert.equal(existsSync(marker), true, "the running command got the stop signal");
    const left = remoteLeftovers(home);
    assert.equal(left.worktrees, 1, label);
    assert.equal(left.refs, "", label);
    for (const run of left.runs.split("\n").filter(Boolean)) {
      assert.equal(readFileSync(join(home, ".cache", "ardia-agent-run", run, "status"), "utf8"), "stopped\n", `${label}: only a stopped marker that blocks a late start may stay`);
      rmSync(join(home, ".cache", "ardia-agent-run", run), { recursive: true });
    }
    const slot = spawnSync(join(repo, "scripts/dev/agent", "locked"), ["cargo", "--wait", "0", "--", "true"], { env: env(), encoding: "utf8", timeout: 10_000 });
    assert.equal(slot.status, 0, `${label}: the cargo slot is free again: ${slot.stderr}`);
  }
});

test("--host says so when the other Mac can't check the snapshot out", { skip: !canLock && "needs lockf or flock" }, () => {
  const home = remoteMac("mini9");
  const failing = mkdtempSync(join(scratch, "remote-git-"));
  const realGit = execFileSync("which", ["git"], { encoding: "utf8" }).trim();
  writeFileSync(join(failing, "git"), `#!/bin/bash\n[[ " $* " == *" worktree add "* ]] && { echo "fatal: simulated checkout failure" >&2; exit 128; }\nexec "${realGit}" "$@"\n`);
  chmodSync(join(failing, "git"), 0o755);
  const result = spawnSync(runScript, ["--host", "mini9", "--", "echo", "never"], { cwd: repo, env: env({ FAKE_REMOTE_PATH: failing }), encoding: "utf8", timeout: 60_000 });
  assert.equal(result.status, 75, result.stderr);
  assert.match(result.stderr, /fatal: simulated checkout failure/);
  assert.match(result.stderr, /couldn't check the snapshot out in mini9:ardia/);
  assert.doesNotMatch(result.stderr, /stayed busy/);
  assert.doesNotMatch(result.stdout, /never/);
  assert.equal(remoteLeftovers(home).refs, "");
  rmSync(join(home, ".cache", "ardia-agent-run"), { recursive: true, force: true });
});

test("--host never sends back a file the command left as the snapshot had it", { skip: !canLock && "needs lockf or flock" }, () => {
  const home = remoteMac("mini9");
  writeFileSync(join(repo, "notes.txt"), "committed\n");
  git("add", "notes.txt");
  git("commit", "-q", "-m", "notes");
  writeFileSync(join(repo, "notes.txt"), "edited while it runs\n");
  try {
    const result = spawnSync(runScript, ["--host", "mini9", "--artifact", "notes.txt", "--", "cat", "notes.txt"], { cwd: repo, env: env(), encoding: "utf8", timeout: 60_000 });
    assert.equal(result.status, 0, result.stderr);
    assert.match(result.stderr, /the command made no notes\.txt on mini9/);
    assert.equal(readFileSync(join(repo, "notes.txt"), "utf8"), "edited while it runs\n");
    const changed = spawnSync(runScript, ["--host", "mini9", "--artifact", "notes.txt", "--", "bash", "-c", "echo rewritten > notes.txt"], { cwd: repo, env: env(), encoding: "utf8", timeout: 60_000 });
    assert.equal(changed.status, 0, changed.stderr);
    assert.equal(readFileSync(join(repo, "notes.txt"), "utf8"), "rewritten\n", "a file the command changed comes back");
    assert.deepEqual(remoteLeftovers(home), { worktrees: 1, refs: "", runs: "" });
  } finally {
    git("reset", "-q", "--soft", "HEAD~1");
    git("restore", "--staged", "notes.txt");
  }
});

test("a dropped stream keeps the run's output on the other Mac and says where", { skip: !canLock && "needs lockf or flock" }, () => {
  const home = remoteMac("mini9");
  const result = spawnSync(runScript, ["--host", "mini9", "--", "bash", "-c", "echo LATE-LINE"], { cwd: repo, env: env({ FAKE_SSH_CUT_STREAM: "mini9" }), encoding: "utf8", timeout: 60_000 });
  assert.equal(result.status, 0, result.stderr);
  const where = result.stderr.match(/dropped before all of its output came back; it is in mini9:(\S+)\/out and err/);
  assert.ok(where, result.stderr);
  assert.equal(readFileSync(join(home, where[1], "out"), "utf8"), "LATE-LINE\n");
  rmSync(join(home, ".cache", "ardia-agent-run"), { recursive: true, force: true });
});

test("a run that ends after the --timeout wait keeps the output it never streamed and says where", { skip: !canLock && "needs lockf or flock" }, () => {
  const home = remoteMac("mini9");
  const streamEnded = join(home, "stream-ended");
  rmSync(streamEnded, { force: true });
  const result = spawnSync(runScript, ["--host", "mini9", "--timeout", "0", "--", "bash", "-c", `for _ in $(seq 1 1200); do [ -e "${streamEnded}" ] && break; sleep 0.025; done; echo AFTER-THE-WAIT; exit 5`], { cwd: repo, env: env({ FAKE_SSH_FINISH_LATE: "mini9" }), encoding: "utf8", timeout: 60_000 });
  assert.equal(result.status, 5, result.stderr);
  assert.doesNotMatch(result.stdout, /AFTER-THE-WAIT/);
  const where = result.stderr.match(/it ended on mini9 after the 0s wait, before all of its output came back; it is in mini9:(\S+)\/out and err/);
  assert.ok(where, result.stderr);
  assert.equal(readFileSync(join(home, where[1], "out"), "utf8"), "AFTER-THE-WAIT\n");
  rmSync(streamEnded);
  rmSync(join(home, ".cache", "ardia-agent-run"), { recursive: true, force: true });
});

test("an auto run in a checkout with no commit yet still waits for a slot here when gh isn't signed in", { skip: !canLock && "needs lockf or flock" }, () => {
  const unborn = join(scratch, "unborn");
  mkdirSync(unborn, { recursive: true });
  execFileSync("git", ["init", "-q", unborn]);
  writeFileSync(join(unborn, "file.txt"), "x\n");
  const result = spawnSync(runScript, ["--", "echo", "RAN-UNBORN"], { cwd: unborn, env: env({ FAKE_POWER: "Battery Power", AC_RUN_HOSTS: "mini9", FAKE_PICK: "mini9" }), encoding: "utf8", timeout: 60_000 });
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stderr, /waiting for a slot here instead/);
  assert.match(result.stdout, /RAN-UNBORN/);
});

test("--artifact under target/ comes back from the slot's CARGO_TARGET_DIR on another Mac", { skip: !canLock && "needs lockf or flock" }, () => {
  const home = remoteMac("mini9");
  rmSync(join(repo, "target", "app"), { recursive: true, force: true });
  const result = spawnSync(runScript, ["--host", "mini9", "--artifact", "target/app", "--", "bash", "-c", 'mkdir -p "$CARGO_TARGET_DIR/app"; echo binary > "$CARGO_TARGET_DIR/app/bin"'], { cwd: repo, env: env(), encoding: "utf8", timeout: 60_000 });
  assert.equal(result.status, 0, result.stderr);
  assert.equal(readFileSync(join(repo, "target", "app", "bin"), "utf8"), "binary\n");
  assert.equal(readFileSync(join(home, "ardia", "target", "agent-run-cargo-build-1", "app", "bin"), "utf8"), "binary\n", "the build output stays for the next incremental build");
  assert.deepEqual(remoteLeftovers(home), { worktrees: 1, refs: "", runs: "" });
  for (const [label, script, status] of [
    ["a run that didn't write it", "true", 0],
    ["a failed run", 'echo partial > "$CARGO_TARGET_DIR/app/bin"; exit 2', 2],
  ]) {
    writeFileSync(join(repo, "target", "app", "bin"), "mine\n");
    const again = spawnSync(runScript, ["--host", "mini9", "--artifact", "target/app", "--", "bash", "-c", script], { cwd: repo, env: env(), encoding: "utf8", timeout: 60_000 });
    assert.equal(again.status, status, `${label}: ${again.stderr}`);
    assert.match(again.stderr, /the command made no target\/app on mini9/, label);
    assert.equal(readFileSync(join(repo, "target", "app", "bin"), "utf8"), "mine\n", `${label} never brings back an older build`);
    assert.deepEqual(remoteLeftovers(home), { worktrees: 1, refs: "", runs: "" }, label);
  }
  rmSync(join(repo, "target"), { recursive: true, force: true });
});

test("--artifact under target/ comes back even when the command writes it in the same clock tick as the run's start", { skip: !canLock && "needs lockf or flock" }, () => {
  const home = remoteMac("mini9");
  const fakes = mkdtempSync(join(scratch, "remote-clock-"));
  const ticks = join(fakes, "ticks");
  mkdirSync(ticks);
  const realFind = execFileSync("bash", ["-c", "command -v find"], { encoding: "utf8" }).trim();
  writeFileSync(
    join(fakes, "find"),
    `#!/bin/bash
[ $# = 3 ] && [ "$2" = -newer ] || exec "${realFind}" "$@"
tick() {
  local count=0 boundary
  for boundary in "${ticks}"/*; do
    [ -e "$boundary" ] && [ -n "$("${realFind}" "$1" -prune -newer "$boundary" 2>/dev/null)" ] && count=$((count + 1))
  done
  echo "$count"
}
ref=$(tick "$3")
"${realFind}" "$1" -print 2>/dev/null | while IFS= read -r path; do [ "$(tick "$path")" -gt "$ref" ] && printf '%s\\n' "$path"; done
mktemp "${ticks}/tick.XXXXXX" >/dev/null
exit 0
`,
  );
  chmodSync(join(fakes, "find"), 0o755);
  rmSync(join(repo, "target", "app"), { recursive: true, force: true });
  const result = spawnSync(runScript, ["--host", "mini9", "--artifact", "target/app", "--", "bash", "-c", 'mkdir -p "$CARGO_TARGET_DIR/app"; echo same-tick > "$CARGO_TARGET_DIR/app/bin"'], { cwd: repo, env: env({ FAKE_REMOTE_PATH: fakes }), encoding: "utf8", timeout: 60_000 });
  assert.equal(result.status, 0, result.stderr);
  assert.doesNotMatch(result.stderr, /made no target\/app/);
  assert.equal(readFileSync(join(repo, "target", "app", "bin"), "utf8"), "same-tick\n");
  assert.deepEqual(remoteLeftovers(home), { worktrees: 1, refs: "", runs: "" });
  rmSync(join(repo, "target"), { recursive: true, force: true });
});

test("--host refuses an option-like host, a non-Mac runner, and --local or --ci beside it", () => {
  for (const args of [["--host", ""], ["--host", "-oProxyCommand=touch /tmp/x"], ["--host", "mini9", "--runner", "ubuntu"], ["--host", "mini9", "--ci"], ["--local", "--host", "mini9"]]) {
    const result = spawnSync(runScript, [...args, "--", "true"], { cwd: repo, env: env(), encoding: "utf8", timeout: 30_000 });
    assert.equal(result.status, 64, `${JSON.stringify(args)}: ${result.stderr}`);
    assert.match(result.stderr, /--host /);
  }
});

test("a blocked Mac tries the least loaded other Mac, leaving itself out by address, name, localhost or a name that resolves to it, before CI", { skip: !canLock && "needs lockf or flock" }, () => {
  const home = remoteMac("mini9");
  const ghBefore = logSize(ghLog);
  const pickBefore = logSize(pickLog);
  const result = spawnSync(runScript, ["--", "echo", "RAN-REMOTE"], {
    cwd: repo,
    env: env({ FAKE_POWER: "Battery Power", FAKE_GH_SIGNED_IN: "1", FAKE_GH_CONCLUSION: "success", AC_RUN_HOSTS: "selfmac selfloop selfname selfalias deadmac mini9", FAKE_SSH_HOSTNAMES: `selfmac=192.0.2.5 selfloop=localhost selfname=${hostname().toUpperCase()} selfalias=selfalias.local deadmac=deadmac.local`, FAKE_PICK: "mini9" }),
    encoding: "utf8",
    timeout: 60_000,
    killSignal: "SIGKILL",
  });
  assert.ifError(result.error);
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stdout, /RAN-REMOTE/);
  assert.match(result.stderr, /this Mac is on battery; trying mini9/);
  assert.equal(logTail(pickLog, pickBefore), "deadmac mini9\n", "this Mac is never a candidate");
  assert.doesNotMatch(logTail(ghLog, ghBefore), /dispatches/);
  assert.deepEqual(remoteLeftovers(home), { worktrees: 1, refs: "", runs: "" });
});

test("with no other Mac free, or the picked one unreachable, it goes to CI", { skip: !canLock && "needs lockf or flock" }, () => {
  remoteMac("mini9");
  for (const [extra, expected] of [
    [{ FAKE_PICK: "localhost" }, /this Mac is on battery; sending it to CI/],
    [{ FAKE_PICK: "mini9", FAKE_SSH_DOWN: "mini9" }, /trying mini9[\s\S]*couldn't push the snapshot to mini9:ardia .*; sending it to CI/],
  ]) {
    const ghBefore = logSize(ghLog);
    const result = spawnSync(runScript, ["--", "true"], {
      cwd: repo,
      env: env({ FAKE_POWER: "Battery Power", FAKE_GH_SIGNED_IN: "1", FAKE_GH_CONCLUSION: "success", AC_RUN_HOSTS: "mini9", ...extra }),
      encoding: "utf8",
      timeout: 60_000,
    });
    assert.equal(result.status, 0, result.stderr);
    assert.match(result.stderr, expected);
    assert.match(logTail(ghLog, ghBefore), /dispatches/);
  }
});

test("with no gh sign-in, a Mac that can't take it leaves the command waiting for a slot here, from where it was started", { skip: !canLock && "needs lockf or flock" }, () => {
  const temp = mkdtempSync(join(scratch, "tmp-"));
  const result = spawnSync(join("..", "scripts/dev/agent", "run"), ["--", "bash", "-c", 'echo "RAN-HERE in $PWD"'], {
    cwd: join(repo, "crates"),
    env: env({ FAKE_POWER: "Battery Power", AC_RUN_HOSTS: "mini9", FAKE_PICK: "mini9", FAKE_SSH_DOWN: "mini9", TMPDIR: temp }),
    encoding: "utf8",
    timeout: 60_000,
  });
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stdout, new RegExp(`RAN-HERE in ${join(repo, "crates")}$`, "m"));
  assert.deepEqual(execFileSync("ls", ["-A", temp], { encoding: "utf8" }).trim(), "", "no snapshot index is left behind");
  assert.match(result.stderr, /couldn't push the snapshot to mini9:ardia \(ssh: connect to host mini9 port 22: Connection refused\), and gh isn't signed in here, so CI can't take it; waiting for a slot here instead/);
  assert.match(result.stdout, /RAN-HERE/);
});

test("when the other Mac's cargo slots stay busy too it goes to CI, and cleans up there", { skip: !canLock && "needs lockf or flock" }, async () => {
  const home = remoteMac("mini9");
  const ready = join(scratch, "remote-busy-ready");
  const release = join(scratch, "remote-busy-release");
  const holder = spawn(join(repo, "scripts/dev/agent", "locked"), ["cargo", "--wait", "10", "--", "bash", "-c", `touch "${ready}"; for _ in $(seq 1 1200); do [ -e "${release}" ] && exit 0; sleep 0.1; done`], { env: env(), stdio: "ignore" });
  const exited = new Promise((resolve) => holder.once("exit", resolve));
  try {
    const deadline = Date.now() + 10_000;
    while (!existsSync(ready) && Date.now() < deadline) await new Promise((r) => setTimeout(r, 50));
    assert.equal(existsSync(ready), true);
    const ghBefore = logSize(ghLog);
    const result = spawnSync(runScript, ["--wait", "1", "--", "echo", "SHOULD-NOT-RUN-REMOTELY"], {
      cwd: repo,
      env: env({ FAKE_GH_SIGNED_IN: "1", FAKE_GH_CONCLUSION: "success", AC_RUN_HOSTS: "mini9", FAKE_PICK: "mini9" }),
      encoding: "utf8",
      timeout: 60_000,
    });
    assert.equal(result.status, 0, result.stderr);
    assert.match(result.stderr, /every cargo slot here stayed busy for 1s; trying mini9/);
    assert.match(result.stderr, /every cargo slot on mini9 stayed busy for 1s; sending it to CI/);
    assert.doesNotMatch(result.stdout, /SHOULD-NOT-RUN-REMOTELY/);
    assert.match(logTail(ghLog, ghBefore), /dispatches/);
    assert.deepEqual(remoteLeftovers(home), { worktrees: 1, refs: "", runs: "" });
  } finally {
    writeFileSync(release, "");
    await exited;
  }
});

test("a Linux run never goes to another Mac, and the guards' opt-in doesn't keep a check run here", { skip: !canLock && "needs lockf or flock" }, () => {
  const pickBefore = logSize(pickLog);
  const sshBefore = logSize(sshLog);
  const linux = spawnSync(runScript, ["--runner", "ubuntu", "--", "true"], {
    cwd: repo,
    env: env({ FAKE_POWER: "Battery Power", FAKE_GH_SIGNED_IN: "1", FAKE_GH_CONCLUSION: "success", AC_RUN_HOSTS: "mini9", FAKE_PICK: "mini9" }),
    encoding: "utf8",
    timeout: 60_000,
  });
  assert.equal(linux.status, 0, linux.stderr);
  assert.equal(logTail(pickLog, pickBefore), "");
  assert.equal(logTail(sshLog, sshBefore), "");
  const ghBefore = logSize(ghLog);
  const checks = spawnSync(runScript, ["--", "scripts/check.sh", "--crates", "ui", "fmt", "clippy"], {
    cwd: repo,
    env: env({ FAKE_POWER: "Battery Power", FAKE_GH_SIGNED_IN: "1", FAKE_GH_CONCLUSION: "success", AC_RUN_HOSTS: "mini9", FAKE_PICK: "mini9", FAKE_SSH_DOWN: "mini9", ARDIA_AGENT_GUARDS: "1" }),
    encoding: "utf8",
    timeout: 60_000,
  });
  assert.equal(checks.status, 0, checks.stderr);
  assert.notEqual(logTail(pickLog, pickBefore), "", checks.stderr);
  assert.match(logTail(ghLog, ghBefore), /dispatches/);
});

function runWithPushWrapper(failCount, errorText, stalledAt) {
  const { began, clockBin } = fakeClock();
  const realGit = execFileSync("which", ["git"], { encoding: "utf8" }).trim();
  const wrapBin = mkdtempSync(join(scratch, "git-wrap-"));
  const pushLog = join(wrapBin, "pushes.log");
  writeFileSync(
    join(wrapBin, "git"),
    `#!/bin/bash
if [ "$1" = "push" ] && [[ " $* " != *" --delete "* ]]; then
  date +%s >> "${pushLog}"
  n=$(wc -l < "${pushLog}" | tr -d ' ')
  if [ "$n" -le "${failCount}" ]; then
    ${stalledAt ? `exec "${realGit}" -c "url.${stalledAt}.insteadOf=${origin}" "$@"` : ""}
    printf '%s\\n' '${errorText.replaceAll("'", "'\\''")}' >&2
    exit 1
  fi
fi
exec "${realGit}" "$@"
`,
  );
  chmodSync(join(wrapBin, "git"), 0o755);
  const ghBefore = existsSync(ghLog) ? readFileSync(ghLog, "utf8").length : 0;
  const result = spawnSync(runScript, ["--ci", "--", "true"], {
    cwd: repo,
    env: env({
      PATH: `${wrapBin}:${clockBin}:${bin}:${process.env.PATH}`,
      FAKE_GH_SIGNED_IN: "1",
      FAKE_GH_CONCLUSION: "success",
      AC_RUN_PUSH_STALL: "1",
    }),
    encoding: "utf8",
    timeout: 60_000,
  });
  const pushedAt = existsSync(pushLog) ? readFileSync(pushLog, "utf8").trim().split("\n").filter(Boolean).map((at) => Number(at) - began) : [];
  const dispatched = (existsSync(ghLog) ? readFileSync(ghLog, "utf8").slice(ghBefore) : "").includes("dispatches");
  return { result, pushes: pushedAt.length, pushedAt, dispatched };
}

function nestedChecksRun(args, extra) {
  const toolchain = mkdtempSync(join(scratch, "toolchain-"));
  const cargoLog = join(toolchain, "cargo.log");
  writeFileSync(join(toolchain, "cargo"), `#!/bin/bash\necho "slot=\${AC_LOCKED_CARGO_SLOT:-none} here=\${GPUI_CHECKS_HERE:-} $*" >> "${cargoLog}"\n`);
  chmodSync(join(toolchain, "cargo"), 0o755);
  const hook = join(origin, "hooks", "pre-receive");
  const pushLog = join(toolchain, "pushes.log");
  writeFileSync(hook, `#!/bin/sh\ncat >> "${pushLog}"\n`);
  chmodSync(hook, 0o755);
  const ghBefore = logSize(ghLog);
  const sshBefore = logSize(sshLog);
  const pickBefore = logSize(pickLog);
  try {
    const base = env({ FAKE_GH_SIGNED_IN: "1", FAKE_GH_CONCLUSION: "success", AC_RUN_HOSTS: "mini9", FAKE_PICK: "mini9", ...extra });
    const result = spawnSync(runScript, args, { cwd: repo, env: { ...base, PATH: `${toolchain}:${base.PATH}` }, encoding: "utf8", timeout: 60_000 });
    return {
      result,
      cargo: existsSync(cargoLog) ? readFileSync(cargoLog, "utf8") : "",
      pushes: existsSync(pushLog) ? readFileSync(pushLog, "utf8") : "",
      gh: logTail(ghLog, ghBefore),
      ssh: logTail(sshLog, sshBefore),
      picked: logTail(pickLog, pickBefore),
    };
  } finally {
    rmSync(hook, { force: true });
  }
}

const lowDisk = { AC_RUN_MIN_FREE_GB: "1000000000" };
const onMac = process.platform === "darwin";

test("--local keeps a check.sh run in its slot here when the disk is short, never pushing agent-check or asking CI or another Mac", { skip: (!canLock && "needs lockf or flock") || (!onMac && "check.sh hands itself to scripts/dev/agent/run only on a Mac") }, () => {
  for (const extra of [lowDisk, { ...lowDisk, FAKE_POWER: "Battery Power" }]) {
    const { result, cargo, pushes, gh, ssh, picked } = nestedChecksRun(["--check", "--local", "--", "scripts/check.sh", "--crates", "ui", "fmt"], extra);
    assert.equal(result.status, 0, result.stderr);
    assert.match(cargo, /^slot=cargo-check-1 here=1 fmt --check /m, "fmt ran once, inside the check slot run --local took");
    assert.equal(cargo.trim().split("\n").length, 1);
    assert.doesNotMatch(result.stderr, /sending it to CI|trying mini9|GB free beside the checkout|on battery/);
    assert.equal(pushes, "", "nothing was pushed to origin");
    assert.doesNotMatch(gh, /dispatches/);
    assert.equal(ssh, "");
    assert.equal(picked, "");
  }
});

test("--local keeps a check.sh run here even when GPUI_CHECKS_CI asks for CI", { skip: !canLock && "needs lockf or flock" }, () => {
  const { result, cargo, pushes, gh } = nestedChecksRun(["--check", "--local", "--", "scripts/check.sh", "--crates", "ui", "fmt"], { ...lowDisk, GPUI_CHECKS_CI: "1" });
  assert.equal(result.status, 0, result.stderr);
  assert.match(cargo, /^slot=cargo-check-1 here=1 fmt --check /m);
  assert.doesNotMatch(result.stderr, /sending it to CI/);
  assert.equal(pushes, "");
  assert.doesNotMatch(gh, /dispatches/);
});

test("waiting here because gh isn't signed in keeps the check.sh run here instead of handing it to scripts/dev/agent/run again", { skip: (!canLock && "needs lockf or flock") || (!onMac && "check.sh hands itself to scripts/dev/agent/run only on a Mac") }, () => {
  const { result, cargo, pushes, ssh } = nestedChecksRun(["--check", "--", "scripts/check.sh", "--crates", "ui", "fmt"], { ...lowDisk, FAKE_GH_SIGNED_IN: "", AC_RUN_HOSTS: "" });
  assert.equal(result.status, 0, result.stderr);
  assert.match(cargo, /^slot=cargo-check-1 here=1 fmt --check /m);
  assert.equal(result.stderr.match(/waiting for a slot here instead/g)?.length, 1, result.stderr);
  assert.equal(pushes, "");
  assert.equal(ssh, "");
});

test("without --local a check.sh run on a short disk still goes to CI", { skip: !canLock && "needs lockf or flock" }, () => {
  const { result, cargo, pushes, gh } = nestedChecksRun(["--check", "--", "scripts/check.sh", "--crates", "ui", "fmt"], { ...lowDisk, AC_RUN_HOSTS: "" });
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stderr, /GB free beside the checkout; sending it to CI/);
  assert.match(gh, /dispatches/);
  assert.match(pushes, /refs\/heads\/agent-check\//);
  assert.equal(cargo, "");
});

test("without --local GPUI_CHECKS_CI still sends a check.sh run that found a free slot here to CI", { skip: !canLock && "needs lockf or flock" }, () => {
  const { result, cargo, pushes, gh } = nestedChecksRun(["--check", "--", "scripts/check.sh", "--crates", "ui", "fmt"], { GPUI_CHECKS_CI: "1", AC_RUN_HOSTS: "" });
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stderr, /--ci; sending it to CI/);
  assert.match(gh, /dispatches/);
  assert.match(pushes, /refs\/heads\/agent-check\//);
  assert.equal(cargo, "");
});

test("agent-check push succeeds on the first try, retries once on a failure, and reports git's error after two failures", { skip: !canLock && "needs lockf or flock" }, () => {
  const firstTry = runWithPushWrapper(0, "fatal: unused");
  assert.equal(firstTry.result.status, 0, firstTry.result.stderr);
  assert.equal(firstTry.pushes, 1);
  assert.equal(firstTry.dispatched, true);

  const retrySuccess = runWithPushWrapper(1, "fatal: transient network hiccup");
  assert.equal(retrySuccess.result.status, 0, retrySuccess.result.stderr);
  assert.equal(retrySuccess.pushes, 2);
  assert.equal(retrySuccess.dispatched, true);

  const twoFailures = runWithPushWrapper(2, "fatal: remote hung up unexpectedly");
  assert.equal(twoFailures.result.status, 75, twoFailures.result.stderr);
  assert.equal(twoFailures.pushes, 2);
  assert.equal(twoFailures.dispatched, false);
  assert.match(twoFailures.result.stderr, /after 2 tries.*fatal: remote hung up unexpectedly/);
});

const unresolved = "fatal: unable to access 'https://github.com/ardia-browser/ardia.git/': Could not resolve host: github.com";

test("a push to CI waits out a network drop, with growing pauses", { skip: !canLock && "needs lockf or flock" }, () => {
  const { result, pushedAt, dispatched } = runWithPushWrapper(4, unresolved);
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(pushedAt, [0, 2, 6, 14, 30]);
  assert.equal(dispatched, true);
  assert.match(result.stderr, /couldn't reach origin \(fatal: .*Could not resolve host: github\.com\); trying again in 2s/);
});

test("a push to CI gives up after 3 minutes without a network", { skip: !canLock && "needs lockf or flock" }, () => {
  const { result, pushedAt, dispatched } = runWithPushWrapper(1000, unresolved);
  assert.equal(result.status, 75, result.stderr);
  assert.deepEqual(pushedAt, [0, 2, 6, 14, 30, 60, 90, 120, 150, 180]);
  assert.equal(dispatched, false);
  assert.match(result.stderr, /after 10 tries; CI can't take it\. git said: .*Could not resolve host/);
});

const workflowCheck = " ! [remote rejected] abc -> agent-check/x (Unable to determine if workflow can be created or updated due to timeout; `workflows` scope may be required.)\nerror: failed to push some refs to 'https://github.com/a/b.git'";

test("a push to CI waits for GitHub's check of the workflow files, longer than for the network", { skip: !canLock && "needs lockf or flock" }, () => {
  const { result, pushedAt, dispatched } = runWithPushWrapper(3, workflowCheck);
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(pushedAt, [0, 15, 45, 75]);
  assert.equal(dispatched, true);
  assert.match(result.stderr, /^run: GitHub ran out of time checking the push for workflow files; trying again in 15s$/m);
  assert.doesNotMatch(result.stderr, /couldn't reach origin|gh auth refresh/);
});

test("a push that GitHub's check of the workflow files keeps refusing ends with the cause and the ways out in one line", { skip: !canLock && "needs lockf or flock" }, (t) => {
  const advice = (when) => {
    const { result, pushedAt, dispatched } = runWithPushWrapper(1000, workflowCheck);
    assert.equal(result.status, 75, `${when}\n${result.stderr}`);
    assert.deepEqual(pushedAt, [0, 15, 45, 75, 105, 135, 165], when);
    assert.equal(dispatched, false, when);
    assert.match(result.stderr, /after 7 tries; CI can't take it\. git said: .*Unable to determine/, when);
    return result.stderr.trim().split("\n").at(-1);
  };
  const same = advice("the same workflow files as main");
  assert.match(same, /^run: GitHub ran out of time .*git merge origin\/main, if main's workflow files are newer; .*gh auth refresh -s workflow; or push over SSH$/);
  const workflows = join(repo, ".github", "workflows");
  mkdirSync(workflows, { recursive: true });
  t.after(() => rmSync(join(repo, ".github"), { recursive: true, force: true }));
  writeFileSync(join(workflows, "a.yml"), "name: a\n");
  assert.match(advice("other workflow files than main"), /git merge origin\/main, since \.github\/workflows here isn't the same as on origin\/main; /);
});

test("a push to CI that gets no answer is stopped and tried again", { skip: !canLock && "needs lockf or flock" }, async (t) => {
  const silent = createServer(() => {});
  t.after(() => silent.close());
  await new Promise((listening) => silent.listen(0, "127.0.0.1", listening));
  const { result, pushedAt, dispatched } = runWithPushWrapper(1, "", `http://127.0.0.1:${silent.address().port}/a.git`);
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(pushedAt, [0, 2]);
  assert.equal(dispatched, true);
  assert.match(result.stderr, /couldn't reach origin \(.*too slow/i);
});

for (const [kind, waits, errors] of [
  ["a dropped connection or a GitHub outage", true, [
    "ssh: connect to host github.com port 22: Operation timed out\nfatal: Could not read from remote repository.",
    "error: RPC failed; curl 56 Recv failure: Connection reset by peer\nfatal: the remote end hung up unexpectedly",
    "fatal: unable to access 'https://github.com/a/b.git/': The requested URL returned error: 503",
    " ! [remote rejected] abc -> agent-check/x (Internal Server Error)",
  ]],
  ["a refused login or a rejected push", false, [
    "remote: Invalid username or token.\nfatal: Authentication failed for 'https://github.com/a/b.git/'",
    "error: RPC failed; HTTP 403 curl 22 The requested URL returned error: 403\nfatal: the remote end hung up unexpectedly",
    "git@github.com: Permission denied (publickey).\nfatal: Could not read from remote repository.",
    " ! [remote rejected] abc -> agent-check/x (pre-receive hook declined)",
    "error: RPC failed; HTTP 413 curl 22 The requested URL returned error: 413\nfatal: the remote end hung up unexpectedly",
  ]],
]) {
  test(`a push to CI ${waits ? "waits after" : "never waits after"} ${kind}`, { skip: !canLock && "needs lockf or flock" }, () => {
    for (const error of errors) {
      const { result, pushedAt, dispatched } = runWithPushWrapper(waits ? 2 : 1000, error);
      assert.equal(result.status, waits ? 0 : 75, `${error}\n${result.stderr}`);
      assert.deepEqual(pushedAt, waits ? [0, 2, 6] : [0, 0], error);
      assert.equal(dispatched, waits, error);
    }
  });
}

test("empty, multiline, whitespace, or flag-like --crates values are rejected by both check.sh and agent/run", { skip: !canLock && "needs lockf or flock" }, () => {
  writeFileSync(join(repo, "crates", "ui", "src", "lib.rs"), "pub fn ui() {}\npub fn guard_check() {}\n");
  for (const args of [
    ["--crates", "", "clippy", "test"],
    ["--crates=", "clippy", "test"],
    ["--crates", " , ", "clippy", "test"],
    ["--crates", "none\nardia-app", "clippy", "test"],
    ["--crates=none\nardia-app", "clippy", "test"],
    ["--crates", "ui\r", "clippy", "test"],
    ["--crates", "no ne", "clippy", "test"],
    ["--crates", "none,ui", "clippy", "test"],
    ["--crates", "ui,", "clippy", "test"],
    ["--crates", "--bogus", "fmt", "clippy", "test"],
    ["--crates=--bogus", "fmt", "clippy", "test"],
  ]) {
    const direct = spawnSync(join(repo, "scripts/check.sh"), args, {
      cwd: repo,
      env: env({ GPUI_CHECKS_HERE: "1" }),
      encoding: "utf8",
      timeout: 30_000,
    });
    assert.equal(direct.status, 64, `${JSON.stringify(args)}: ${direct.stderr}`);
    assert.match(direct.stderr, /check: (--crates|invalid crate name)/, JSON.stringify(args));

    const ghBefore = existsSync(ghLog) ? readFileSync(ghLog, "utf8").length : 0;
    const viaRun = spawnSync(runScript, ["--ci", "--", "scripts/check.sh", ...args], {
      cwd: repo,
      env: env({ FAKE_GH_SIGNED_IN: "1", FAKE_GH_CONCLUSION: "success" }),
      encoding: "utf8",
      timeout: 30_000,
    });
    assert.equal(viaRun.status, 64, `${JSON.stringify(args)}: ${viaRun.stderr}`);
    assert.match(viaRun.stderr, /--crates has an invalid crate list/, JSON.stringify(args));
    assert.equal((existsSync(ghLog) ? readFileSync(ghLog, "utf8").slice(ghBefore) : "").includes("dispatches"), false);
  }
});

test("--touched CI fallback fails loudly on invalid --print-touched output or failing git status", { skip: !canLock && "needs lockf or flock" }, () => {
  writeFileSync(join(repo, "crates", "ui", "src", "lib.rs"), "pub fn ui() {}\npub fn touched_guard() {}\n");
  const realChecks = readFileSync(join(repo, "scripts/check.sh"));
  try {
    for (const [label, body, expected] of [
      ["exits non-zero", "#!/bin/bash\nexit 65\n", /couldn't resolve --touched crates/],
      ["prints empty", "#!/bin/bash\nexit 0\n", /invalid crate list: ''/],
      ["prints multiline none+crate", "#!/bin/bash\nprintf 'none\\nardia-app\\n'\n", /invalid crate list:/],
      ["prints trailing blank line", "#!/bin/bash\nprintf 'none\\n\\n'\n", /invalid crate list:/],
      ["prints whitespace split no ne", "#!/bin/bash\nprintf 'no ne\\n'\n", /invalid crate list: 'no ne'/],
      ["prints flag token", "#!/bin/bash\nprintf -- '--bogus\\n'\n", /invalid crate list: '--bogus'/],
      ["prints none with dirty crates", "#!/bin/bash\necho none\n", /returned 'none' while crates\/ has local changes/],
    ]) {
      writeFileSync(join(repo, "scripts/check.sh"), body);
      chmodSync(join(repo, "scripts/check.sh"), 0o755);
      const ghBefore = existsSync(ghLog) ? readFileSync(ghLog, "utf8").length : 0;
      const result = spawnSync(runScript, ["--ci", "--", "scripts/check.sh", "--touched", "fmt", "clippy", "test"], {
        cwd: repo,
        env: env({ FAKE_GH_SIGNED_IN: "1", FAKE_GH_CONCLUSION: "success" }),
        encoding: "utf8",
        timeout: 30_000,
      });
      assert.equal(result.status, 1, `${label}: ${result.stderr}`);
      assert.match(result.stderr, expected, label);
      assert.equal((existsSync(ghLog) ? readFileSync(ghLog, "utf8").slice(ghBefore) : "").includes("dispatches"), false, `${label} must not dispatch CI`);
    }

    writeFileSync(join(repo, "scripts/check.sh"), "#!/bin/bash\necho none\n");
    chmodSync(join(repo, "scripts/check.sh"), 0o755);
    const realGit = execFileSync("which", ["git"], { encoding: "utf8" }).trim();
    const wrapBin = mkdtempSync(join(scratch, "git-status-fail-"));
    writeFileSync(
      join(wrapBin, "git"),
      `#!/bin/bash
if [[ " $* " == *" status --porcelain -- crates"* ]]; then
  echo "fatal: simulated git status failure" >&2
  exit 128
fi
exec "${realGit}" "$@"
`,
    );
    chmodSync(join(wrapBin, "git"), 0o755);
    const ghBefore = existsSync(ghLog) ? readFileSync(ghLog, "utf8").length : 0;
    const statusFail = spawnSync(runScript, ["--ci", "--", "scripts/check.sh", "--touched", "fmt", "clippy", "test"], {
      cwd: repo,
      env: env({ PATH: `${wrapBin}:${bin}:${process.env.PATH}`, FAKE_GH_SIGNED_IN: "1", FAKE_GH_CONCLUSION: "success" }),
      encoding: "utf8",
      timeout: 30_000,
    });
    assert.equal(statusFail.status, 1, statusFail.stderr);
    assert.match(statusFail.stderr, /couldn't check crates\/ status to verify --touched result 'none'/);
    assert.equal((existsSync(ghLog) ? readFileSync(ghLog, "utf8").slice(ghBefore) : "").includes("dispatches"), false);
  } finally {
    writeFileSync(join(repo, "scripts/check.sh"), realChecks);
    chmodSync(join(repo, "scripts/check.sh"), 0o755);
  }
});

function dispatchOf(args, extraEnv = {}) {
  const ghBefore = existsSync(ghLog) ? readFileSync(ghLog, "utf8").length : 0;
  const result = spawnSync(runScript, args, { cwd: repo, env: env({ FAKE_GH_SIGNED_IN: "1", FAKE_GH_CONCLUSION: "success", ...extraEnv }), encoding: "utf8", timeout: 60_000 });
  const calls = logTail(ghLog, ghBefore);
  const dispatch = calls.split("\n").find((line) => line.includes("dispatches"));
  return { result, dispatch, calls };
}

test("--runner ubuntu goes to CI even with a free slot here, and dispatches the ubuntu runner", { skip: !canLock && "needs lockf or flock" }, () => {
  const { result, dispatch } = dispatchOf(["--wait", "1", "--runner", "ubuntu", "--", "bash", "-c", "echo RAN_HERE"]);
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stderr, /--runner ubuntu; sending it to CI/);
  assert.doesNotMatch(result.stdout, /RAN_HERE/, "a Mac slot never runs a Linux command");
  assert.match(dispatch, /workflows\/agent-check\.yml\/dispatches .*inputs\[sha\]=/);
  assert.match(dispatch, /inputs\[runner\]=ubuntu /);
});

test("--runner ubuntu refuses --local, which can't run Linux here", { skip: !canLock && "needs lockf or flock" }, () => {
  const { result, dispatch } = dispatchOf(["--local", "--runner", "ubuntu", "--", "echo", "RAN_HERE"]);
  assert.equal(result.status, 64, result.stderr);
  assert.match(result.stderr, /--runner ubuntu runs only on CI, so it can't take --local/);
  assert.doesNotMatch(result.stdout, /RAN_HERE/);
  assert.equal(dispatch, undefined);
});

test("--runner ubuntu without a gh sign-in stops with 75 instead of running on this Mac", { skip: !canLock && "needs lockf or flock" }, () => {
  const { result, dispatch } = dispatchOf(["--wait", "1", "--runner", "ubuntu", "--", "echo", "RAN_HERE"], { FAKE_GH_SIGNED_IN: "" });
  assert.equal(result.status, 75, result.stderr);
  assert.match(result.stderr, /gh isn't signed in here, so CI can't take it/);
  assert.doesNotMatch(result.stdout, /RAN_HERE/);
  assert.equal(dispatch, undefined);
});

test("--runner macos still runs in a free slot here", { skip: !canLock && "needs lockf or flock" }, () => {
  const { result, dispatch } = dispatchOf(["--wait", "1", "--runner", "macos", "--", "echo", "RAN_HERE"]);
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stdout, /RAN_HERE/);
  assert.equal(dispatch, undefined);
});

for (const runner of ["windows", "windows-latest", "windows-arm"]) {
  test(`--runner ${runner} goes to CI even with a free slot here, and dispatches that runner`, () => {
    const { result, dispatch } = dispatchOf(["--runner", runner, "--", "bash", "-c", "echo RAN_HERE"]);
    assert.equal(result.status, 0, result.stderr);
    assert.match(result.stderr, new RegExp(`--runner ${runner}; sending it to CI`));
    assert.doesNotMatch(result.stdout, /RAN_HERE/, "a Mac slot never runs a Windows command");
    assert.match(dispatch, /workflows\/agent-check\.yml\/dispatches .*inputs\[sha\]=/);
    assert.match(dispatch, new RegExp(`inputs\\[runner\\]=${runner} `));
    assert.match(dispatch, /-f ref=main/);
  });

  test(`--runner ${runner} with --ci dispatches that runner`, () => {
    const { result, dispatch } = dispatchOf(["--ci", "--runner", runner, "--", "true"]);
    assert.equal(result.status, 0, result.stderr);
    assert.match(dispatch, new RegExp(`inputs\\[runner\\]=${runner} `));
  });

  test(`--runner ${runner} refuses --local, which can't run Windows here`, () => {
    const { result, dispatch } = dispatchOf(["--local", "--runner", runner, "--", "echo", "RAN_HERE"]);
    assert.equal(result.status, 64, result.stderr);
    assert.match(result.stderr, new RegExp(`--runner ${runner} runs only on CI, so it can't take --local`));
    assert.doesNotMatch(result.stdout, /RAN_HERE/);
    assert.equal(dispatch, undefined);
  });

  test(`--runner ${runner} without a gh sign-in stops with 75 instead of running on this Mac`, () => {
    const { result, dispatch } = dispatchOf(["--wait", "1", "--runner", runner, "--", "echo", "RAN_HERE"], { FAKE_GH_SIGNED_IN: "" });
    assert.equal(result.status, 75, result.stderr);
    assert.match(result.stderr, /gh isn't signed in here, so CI can't take it/);
    assert.doesNotMatch(result.stdout, /RAN_HERE/);
    assert.equal(dispatch, undefined);
  });
}

function runnerPicker(t) {
  const checkout = join(scratch, "picker");
  mkdirSync(join(checkout, "scripts/dev/agent"), { recursive: true });
  mkdirSync(join(checkout, "scripts", "lib"), { recursive: true });
  t.after(() => rmSync(checkout, { recursive: true, force: true }));
  copyFileSync(join(here, "run"), join(checkout, "scripts/dev/agent", "run"));
  copyFileSync(join(here, "..", "..", "lib", "current-copy.sh"), join(checkout, "scripts", "lib", "current-copy.sh"));
  const files = {
    "lab/ios.sh": "xcodebuild test -scheme Ardia\n",
    "lab/app.sh": "ls target/Ardia.app/Contents\n",
    "lab/probe.sh": "sw_vers -productVersion\n",
    "lab/outer.sh": ". ./probe.sh\nbash lab/outer.sh\n",
    "lab/disk.sh": "curl -fsSLO https://example.invalid/Ardia-1.dmg\n",
    "lab/bundle-wrap.sh": "scripts/check.sh --crates state\n",
    "scripts/ci/xcode-cache-build.sh": "xcodebuild -version\n",
    "lab/matrix": "#!/usr/bin/env bash\ncargo test\n",
    "lab/reader": "#!/usr/bin/env python3\nprint('cargo test')\n",
    "lab/portable.sh": 'case "$(uname -s)" in Darwin) echo mac ;; esac\ncargo test -p state\n',
    "tools/checks/lint-patterns.sh": "echo brew install ast-grep\n",
    "scripts/ci/signing.test.mjs": "const tool = 'codesign';\n",
  };
  for (const [path, text] of Object.entries(files)) {
    mkdirSync(dirname(join(checkout, path)), { recursive: true });
    writeFileSync(join(checkout, path), text);
  }
  const at = (...args) => execFileSync("git", ["-C", checkout, ...author, ...args], { stdio: "ignore" });
  at("init", "-q", "-b", "topic");
  at("add", ".");
  at("commit", "-q", "-m", "init");
  at("remote", "add", "origin", origin);
  return (args, extra = {}) => {
    const before = logSize(ghLog);
    const result = spawnSync(join(checkout, "scripts/dev/agent", "run"), args, { cwd: checkout, env: env({ FAKE_GH_SIGNED_IN: "1", FAKE_GH_CONCLUSION: "success", ...extra }), encoding: "utf8", timeout: 60_000 });
    assert.equal(result.status, args.includes("--artifact") ? 1 : 0, result.stderr);
    return { stderr: result.stderr, runner: logTail(ghLog, before).match(/inputs\[runner\]=(\S+)/)?.[1] };
  };
}

test("--ci without --runner picks ubuntu for portable commands and says what it leaves out", (t) => {
  const pick = runnerPicker(t);
  for (const command of [
    ["true"],
    ["cargo", "test", "-p", "state", "--lib", "reopen"],
    ["cargo", "test", "-p", "app", "--lib", "opened_tabs"],
    ["scripts/check.sh", "--crates", "ui,app", "fmt", "lint", "clippy", "test"],
    ["bash", "-c", "scripts/check.sh --crates app clippy; cargo test -p app --lib metallic"],
    ["node", "--test", "scripts/ci/signing.test.mjs"],
    ["python3", "-IB", "scripts/ci/test-runner.test.py"],
    ["tools/checks/lint-patterns.sh", "--test"],
    ["bash", "lab/portable.sh"],
  ]) {
    const { stderr, runner } = pick(["--ci", "--", ...command]);
    assert.equal(runner, "ubuntu", command.join(" "));
    assert.match(stderr, /runner ubuntu, because nothing in the command needs a Mac; it doesn't compile cfg\(target_os = "macos"\) code/);
  }
});

test("--ci without --runner keeps a Mac for commands that need one and names the reason", (t) => {
  const pick = runnerPicker(t);
  for (const [reason, ...command] of [
    [/names xcodebuild/, "xcodebuild", "-version"],
    [/names swift/, "swift", "test"],
    [/names xcrun/, "bash", "-c", "true && xcrun metal -v"],
    [/names codesign/, "/usr/bin/codesign", "-dv", "x"],
    [/names lldb/, "lldb", "--batch"],
    [/names film-flow/, "scripts/dev/agent/film-flow", "--list"],
    [/names verify-ui/, "verify-ui"],
    [/names xcframework/, "scripts/mobile/build-xcframework.sh"],
    [/names apps\/ios/, "ls", "apps/ios"],
    [/names gpui_apple/, "cargo", "test", "-p", "gpui_apple"],
    [/names gpui_macos/, "cargo", "test", "-p", "gpui_macos"],
    [/names macos_harnesses/, "cargo", "test", "-p", "app", "--test", "macos_harnesses"],
    [/names webkit/, "scripts/check.sh", "--crates", "app,webkit", "clippy"],
    [/names hotpatch/, "cargo", "test", "-p", "hotpatch"],
    [/names macos/i, "cargo", "test", "-p", "app", "--lib", "child_cpu::macos"],
    [/names metal/, "cargo", "test", "-p", "gpui", "metal"],
    [/names open/, "bash", "-c", "open -g -n x"],
    [/names \.app/, "ls", "target/Ardia.app"],
    [/builds the app bundle/, "scripts/check.sh", "--crates", "ui", "bundle"],
    [/builds the app bundle/, "scripts/check.sh", "--crates", "ui"],
    [/lab\/ios\.sh uses xcodebuild/, "bash", "lab/ios.sh"],
    [/lab\/probe\.sh uses sw_vers/, "lab/probe.sh", "2"],
    [/lab\/probe\.sh uses sw_vers/, "bash", "lab/outer.sh"],
    [/lab\/disk\.sh uses \.dmg/, "bash", "lab/disk.sh"],
    [/names .*mac/, "bash", "addr-mac/gone.sh"],
    [/an encoded script this can't read/, "bash", "-c", "echo aGk= | base64 -d | bash"],
    [/lab\/app\.sh uses \.app\/Contents/, "bash", "-c", "./lab/app.sh; true"],
    [/lab\/bundle-wrap\.sh runs check\.sh bundle/, "bash", "lab/bundle-wrap.sh"],
    [/scripts\/ci\/xcode-cache-build\.sh uses xcodebuild/, "scripts/ci/xcode-cache-build.sh"],
  ]) {
    const { stderr, runner } = pick(["--ci", "--", ...command]);
    assert.equal(runner, "macos", `${command.join(" ")}: ${stderr}`);
    assert.match(stderr, reason);
    assert.match(stderr, /runner macos, because .* \(--runner ubuntu overrides it\)/);
  }
  const built = pick(["--ci", "--artifact", "target/debug/app", "--", "cargo", "build", "-p", "app"]);
  assert.equal(built.runner, "macos");
  assert.match(built.stderr, /--artifact brings back a program built for this Mac/);
  const builtWithDir = pick(["--ci", "--artifact", "target/probe/debug/app", "--", "cargo", "build", "-p", "app", "--target-dir", "target/probe"]);
  assert.equal(builtWithDir.runner, "macos");
  assert.match(builtWithDir.stderr, /--artifact brings back a program built for this Mac/);
  const crossBuilt = pick(["--ci", "--artifact", "target/x86_64-unknown-linux-gnu/debug/app", "--", "cargo", "build", "-p", "app", "--target", "x86_64-unknown-linux-gnu"]);
  assert.equal(crossBuilt.runner, "ubuntu");
});

test("an explicit --runner always wins over the command, and a run that wasn't sent to CI by hand keeps macos", (t) => {
  const pick = runnerPicker(t);
  for (const runner of ["macos", "macos-26", "macos-15", "ubuntu", "ubuntu-24.04", "ubuntu-24.04-arm", "windows", "windows-latest", "windows-arm"]) {
    for (const command of [["true"], ["xcodebuild", "-version"]]) {
      const chosen = pick(["--ci", "--runner", runner, "--", ...command]);
      assert.equal(chosen.runner, runner, `${runner} ${command}`);
      assert.doesNotMatch(chosen.stderr, /runner \S+, because/);
    }
  }
  assert.equal(pick(["--", "true"], { FAKE_POWER: "Battery Power" }).runner, "macos");
});

test("a Rust or film command on a Mac without a Rust cache is sent with a warning, and nothing else is warned about", (t) => {
  const pick = runnerPicker(t);
  const warning = /run: warning: macos-\d+ has no Rust build cache, so what (\S+) compiles there starts cold.*Use --runner macos unless/;
  const rust = [
    ["cargo", "cargo", "test", "-p", "state"],
    ["cargo", "bash", "-c", "true && ~/.cargo/bin/cargo build"],
    ["check.sh", "scripts/check.sh", "--crates", "ui", "clippy"],
    ["macos.sh", "bash", "-c", "scripts/build/macos.sh --out target/a"],
    ["film-flow", "scripts/dev/agent/film-flow", "--list"],
    ["film-macos-app", "scripts/dev/agent/film-macos-app", "after", "--out", "target/after"],
    ["cargo", "bash", "lab/portable.sh"],
    ["cargo", "lab/matrix"],
  ];
  for (const [named, ...command] of rust) {
    const sent = pick(["--ci", "--runner", "macos-26", "--", ...command]);
    assert.equal(sent.runner, "macos-26", "the run still goes where it was asked to");
    assert.equal(sent.stderr.match(warning)?.[1], named, `${command.join(" ")}: ${sent.stderr}`);
    assert.doesNotMatch(pick(["--ci", "--runner", "macos", "--", ...command]).stderr, /warning/, command.join(" "));
  }
  assert.match(pick(["--ci", "--runner", "macos-15", "--", "cargo", "test"]).stderr, warning);
  for (const command of [["swift", "test"], ["xcodebuild", "-version"], ["node", "--test", "scripts/ci/signing.test.mjs"], ["cat", "Cargo.toml"], ["node", "--test", "scripts/lib/cargo-path.test.mjs"], ["bash", "lab/ios.sh"], ["lab/reader"]]) {
    assert.doesNotMatch(pick(["--ci", "--runner", "macos-26", "--", ...command]).stderr, /warning/, command.join(" "));
  }
});

test("testing gpui_windows without gpui_platform on Windows is sent with a warning that names the command to use", (t) => {
  const pick = runnerPicker(t);
  const warning = /run: warning: tests of gpui_windows alone end at once with STATUS_ENTRYPOINT_NOT_FOUND.*cargo test -p gpui_windows -p gpui_platform --features gpui_windows\/test-support --lib/;
  const alone = [
    ["windows", "cargo", "test", "-p", "gpui_windows", "-p", "ui", "--lib"],
    ["windows-latest", "cargo", "+nightly", "test", "--package=gpui_windows"],
    ["windows-arm", "cargo", "nextest", "run", "--lib", "-pgpui_windows"],
    ["windows", "bash", "-c", "cargo test -p 'gpui_windows' --lib window_frame && cargo test -p app --lib"],
    ["windows", "bash", "-c", "cargo test -p gpui_platform; cargo test --package gpui_windows"],
    ["windows", "bash", "-c", "cargo test \\\n  -p gpui_windows --lib"],
  ];
  for (const [runner, ...command] of alone) assert.match(pick(["--ci", "--runner", runner, "--", ...command]).stderr, warning, command.join(" "));
  const fine = [
    ["cargo", "test", "-p", "gpui_windows", "-p", "gpui_platform", "--features", "gpui_windows/test-support", "--lib"],
    ["cargo", "test", "-p", "gpui_windows", "-p", "app"],
    ["bash", "-c", "cargo test -p gpui_windows \\\n  -p gpui_platform --lib"],
    ["cargo", "test", "--no-run", "-p", "gpui_windows"],
    ["cargo", "test", "-p", "ui", "gpui_windows"],
    ["cargo", "clippy", "-p", "gpui_windows"],
    ["scripts/check.sh", "--crates", "gpui_windows", "test"],
  ];
  for (const command of fine) assert.doesNotMatch(pick(["--ci", "--runner", "windows", "--", ...command]).stderr, /warning/, command.join(" "));
  assert.doesNotMatch(pick(["--ci", "--runner", "ubuntu", "--", ...alone[0].slice(1)]).stderr, /warning/);
});

test("a command of 100,000 characters is read to its end and sent, on every route that reads it", (t) => {
  const pick = runnerPicker(t);
  const long = `echo ${"q1w2e3r4".repeat(12_500)}`;
  const sent = (route, end) => {
    const result = pick([...route, "--", "bash", "-c", `${long}; ${end}`]);
    assert.ok(result.runner, `${route.join(" ")} sends it: ${result.stderr.slice(-300)}`);
    return result;
  };
  assert.match(sent(["--ci"], "bash lab/probe.sh").stderr, /runner macos, because lab\/probe\.sh uses sw_vers/);
  assert.equal(sent(["--ci"], "true").runner, "ubuntu");
  assert.match(sent(["--ci"], "scripts/check.sh --crates state").stderr, /runner macos, because check\.sh builds the app bundle/);
  assert.match(sent(["--ci", "--runner", "macos-26"], "lab/matrix").stderr, /warning: macos-26 has no Rust build cache, so what cargo compiles/);
  assert.match(sent(["--ci", "--runner", "windows"], "cargo test -p gpui_windows").stderr, /warning: tests of gpui_windows alone/);
});

test("scripts/dev/agent/run never replaces text inside a command with bash itself, which takes minutes for a long one on a Mac", () => {
  const replaced = [...readFileSync(join(here, "run"), "utf8").matchAll(/\$\{([A-Za-z_@*][A-Za-z0-9_]*)(?:\[[^\]]*\])?\/\//g)].map(([, name]) => name);
  assert.deepEqual(replaced, ["added"], "use tr or awk, as words_of does; only a short list of file names is replaced in bash");
});

test("the crates that keep the gpui_windows warning quiet all bring gpui_platform in, which turns the manifest on", () => {
  const listed = readFileSync(join(here, "run"), "utf8").match(/brings_the_manifest="\$package_flag\(([a-z_|-]+)\)/)[1].split("|");
  assert.ok(listed.includes("gpui_platform"));
  const manifest = (crate) => [`crates/${crate}/Cargo.toml`, `third_party/gpui/${crate}/Cargo.toml`].map((path) => join(here, "../../..", path)).find(existsSync);
  assert.match(readFileSync(manifest("gpui_platform"), "utf8"), /^gpui = \{[^}]*"windows-manifest"/m);
  for (const crate of listed.filter((name) => name !== "gpui_platform")) {
    const sections = readFileSync(manifest(crate), "utf8").split(/^(?=\[)/m);
    const always = sections.filter((section) => /^\[(dev-)?dependencies\]/.test(section)).join("");
    assert.match(always, /^gpui_platform(\.workspace = true| = \{(?![^}]*optional = true))/m, crate);
  }
});

test("a pinned --runner macos-26 or macos-15 goes to CI even with a free slot here, and never to --local or another Mac", { skip: !canLock && "needs lockf or flock" }, () => {
  for (const runner of ["macos-26", "macos-15"]) {
    const older = dispatchOf(["--wait", "1", "--runner", runner, "--", "bash", "-c", "echo RAN_HERE"]);
    assert.equal(older.result.status, 0, older.result.stderr);
    assert.doesNotMatch(older.result.stdout, /RAN_HERE/);
    assert.ok(older.dispatch.includes(`inputs[runner]=${runner} `));
  }
  for (const args of [["--local"], ["--host", "mini9"]]) {
    const { result, dispatch } = dispatchOf([...args, "--runner", "macos-15", "--", "echo", "RAN_HERE"]);
    assert.equal(result.status, 64, result.stderr);
    assert.equal(dispatch, undefined);
  }
});

test("an unknown --runner is refused before anything is pushed or dispatched", () => {
  for (const runner of ["win", "macos-14", "macos-27", "macos-15-large", "windows-x64", "Windows", "windows-2025", "windows-11-arm", ""]) {
    const { result, dispatch } = dispatchOf(["--ci", "--runner", runner, "--", "true"]);
    assert.equal(result.status, 64, `${JSON.stringify(runner)}: ${result.stderr}`);
    assert.match(result.stderr, /--runner is macos, macos-26, macos-15, ubuntu, ubuntu-24\.04, ubuntu-24\.04-arm, windows, windows-latest or windows-arm/, JSON.stringify(runner));
    assert.equal(dispatch, undefined, JSON.stringify(runner));
  }
});

test("--help names every runner", () => {
  const result = spawnSync(runScript, ["--help"], { cwd: repo, env: env(), encoding: "utf8", timeout: 10_000 });
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stdout, /--runner macos\|macos-26\|macos-15\|ubuntu\|ubuntu-24\.04\|ubuntu-24\.04-arm\|windows\|windows-latest\|windows-arm/);
  assert.match(result.stdout, /windows-latest \(x64\) or windows-11-arm \(Arm64\)/);
  assert.match(result.stdout, /Without --runner it picks Ubuntu, unless the command/);
  assert.match(result.stdout, /--artifact target\/captures -- bash -c/);
  assert.match(result.stdout, /GPUI_ATTACHED_CAPTURE_DIR="\$\(cygpath -w "\$PWD\/target\/captures"\)" scripts\/check\.sh attached/);
});

const workflowText = readFileSync(join(here, "..", "..", "..", ".github", "workflows", "agent-check.yml"), "utf8").split("\n  cleanup:")[0];
const workflowSteps = workflowText.split(/\n(?=      - )/);
const stepWith = (pattern) => {
  const found = workflowSteps.filter((step) => pattern.test(step));
  assert.equal(found.length, 1, `exactly one Agent check step matches ${pattern}`);
  return found[0];
};

test("the Agent check workflow offers exactly the runners scripts/dev/agent/run accepts", () => {
  const options = Array.from(workflowText.split("      downloads:")[0].matchAll(/^          - ([\w.-]+)$/gm), ([, name]) => name);
  const accepted = readFileSync(runScript, "utf8").match(/^  \*\) say "--runner is ([^"]+)"/m)[1].replace(" or ", ", ").split(", ");
  assert.deepEqual(options.toSorted(), accepted.toSorted());
  assert.deepEqual(options, ["macos", "macos-26", "macos-15", "ubuntu", "ubuntu-24.04", "ubuntu-24.04-arm", "windows", "windows-latest", "windows-arm"]);
});

test("the Agent check workflow builds macos and ubuntu on Blacksmith and only pinned Macs and the two pinned Ubuntus on GitHub", () => {
  const runsOn = workflowText.match(/^  run:\n(?:.*\n)*?    runs-on: (.+)$/m)[1];
  const pick = (runner) => {
    for (const [, name, label] of runsOn.matchAll(/inputs\.runner == '([a-z0-9.-]+)' && '([^']+)'/g)) if (name === runner) return label;
    return runsOn.match(/\|\| '([^']+)' \}\}$/)[1];
  };
  assert.equal(pick("macos-15"), "macos-15");
  assert.equal(pick("windows"), "blacksmith-16vcpu-windows-2025");
  assert.equal(pick("windows-latest"), "windows-latest");
  assert.equal(pick("windows-arm"), "windows-11-arm");
  assert.equal(pick("ubuntu"), "blacksmith-8vcpu-ubuntu-2404");
  assert.equal(pick("ubuntu-24.04"), "ubuntu-24.04");
  assert.equal(pick("ubuntu-24.04-arm"), "ubuntu-24.04-arm");
  assert.equal(pick("macos-26"), "macos-26");
  assert.equal(pick("macos"), "blacksmith-12vcpu-macos-27");
});

test("on Windows the Agent check workflow checks out committed line endings and runs everything under Git Bash", () => {
  assert.match(workflowText, /    defaults:\n      run:\n        shell: bash\n/);
  const lineEndings = stepWith(/core\.autocrlf false/);
  assert.match(lineEndings, /if: runner\.os == 'Windows'/);
  assert.ok(workflowText.indexOf(lineEndings) < workflowText.indexOf("ref: ${{ inputs.sha }}"), "autocrlf is off before the checkout");
  assert.match(stepWith(/^      - name: Run\n/), /exec bash -c "\$AGENT_COMMAND"/);
});

test("on Windows the Agent check workflow uses the MSVC toolchain, lld-link, and the Windows test profile", () => {
  const toolchain = stepWith(/^      - name: Toolchain\n/);
  const hosts = workflowText.match(/^      AGENT_RUST_HOST: (.+)$/m)[1];
  assert.match(hosts, /inputs\.runner == 'windows' && 'x86_64-pc-windows-msvc'/);
  assert.match(hosts, /inputs\.runner == 'windows-latest' && 'x86_64-pc-windows-msvc'/);
  assert.match(hosts, /inputs\.runner == 'windows-arm' && 'aarch64-pc-windows-msvc'/);
  assert.match(hosts, /\|\| '' \}\}$/, "macOS and Ubuntu keep rustup's own host");
  assert.match(toolchain, /rustup set default-host "\$AGENT_RUST_HOST"/);
  assert.ok(toolchain.indexOf("rustup set default-host") < toolchain.indexOf("rustup.sh toolchain install"), "the host is pinned before the toolchain installs");
  assert.match(toolchain, /^ +RUSTUP_INIT_HOST="\$AGENT_RUST_HOST" \.agent-check-tools\/scripts\/ci\/rustup\.sh$/m, "a missing rustup is installed for the runner's own MSVC host, never sh.rustup.rs's windows-gnu guess");
  const helper = readFileSync(join(here, "..", "..", "ci", "rustup.sh"), "utf8");
  assert.match(helper, /static\.rust-lang\.org\/rustup\/dist\/\$host\/rustup-init\$suffix/);
  assert.match(helper, /--default-host "\$host"/);
  assert.match(toolchain, /\[ "\$host" = "\$AGENT_RUST_HOST" \]/);
  assert.match(toolchain, /CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER=lld-link/);
  assert.match(toolchain, /CARGO_TARGET_AARCH64_PC_WINDOWS_MSVC_LINKER=lld-link/);
  assert.match(toolchain, /echo "CARGO_PROFILE_DEV_DEBUG=0"/);
  assert.match(toolchain, /echo "CARGO_PROFILE_TEST_DEBUG=0"/);
  assert.match(stepWith(/^      - id: layout\n/), /echo "CARGO_PROFILE_TEST_OPT_LEVEL=0"/);
  assert.match(toolchain, /if \[ "\$\{AGENT_LEGACY:-false\}" = true \] && \[ "\$\{CARGO_PROFILE_TEST_OPT_LEVEL:-\}" = 0 \]/);
  assert.doesNotMatch(toolchain, /CARGO_PROFILE_TEST_OPT_LEVEL=/);
  assert.match(stepWith(/Add-MpPreference/), /if: runner\.os == 'Windows'/);
});

test("on windows-arm the Agent check workflow closes Windows' setup screen before the command, and only there", () => {
  const step = stepWith(/clear-windows-desktop\.ps1/);
  assert.match(step, /^        if: inputs\.runner == 'windows-arm'\n        continue-on-error: true\n        timeout-minutes: 2\n        shell: powershell$/m);
  assert.equal(workflowSteps.indexOf(step) + 1, workflowSteps.findIndex((next) => /^      - name: Run\n/.test(next)), "it runs right before the command");
  const script = readFileSync(join(here, "..", "..", "ci", "clear-windows-desktop.ps1"), "utf8");
  assert.match(script, /-Name DisablePrivacyExperience -Value 1/, "the screen doesn't come back");
  assert.match(script, /for \(\$look = 0; \$look -lt 60 /, "it gives up in half a minute");
  assert.match(script, /\n\$front = \(Get-FrontProcess\)\.ProcessName\nif \(\$quiet -ge \$quietLooks -and \$front -eq "explorer"\) \{\n/, "it looks once more before it says the desktop is clear");
  assert.deepEqual(script.match(/Stop-Process[^\n]*/g), ["Stop-Process -Id $front.Id -Force -ErrorAction SilentlyContinue"], "it ends only the process that owns the window in front");
  assert.doesNotMatch(script, /-Name \$|Get-Process -Name/, "it never picks a process by name");
  const film = readFileSync(join(here, "..", "..", "..", ".github", "workflows", "maintenance.yml"), "utf8");
  assert.match(film, /^            \/scripts\/ci\/clear-windows-desktop\.ps1$/m, "the film workflow has the script, as the guide for Arm64 films needs");
});

test("windows and both pinned Ubuntus skip Blacksmith caches and agent-check never writes a cache or commits a sticky disk", () => {
  assert.doesNotMatch(workflowText, /id: windows-cache\b|gpui-windows-v4-rust-|gpui-linux-v3|gpui-ubuntu-2404-dev-packages/, "agent-check skips dead and cross-provider caches");
  assert.doesNotMatch(workflowText, /actions\/cache\/save@|rust-cache-save/, "the Agent check workflow never writes a cache");
  const sticky = stepWith(/useblacksmith\/stickydisk@/);
  assert.match(sticky, /if: inputs\.runner == 'ubuntu' && steps\.layout\.outputs\.legacy == 'true'/);
  assert.match(sticky, /commit: 'false'/);
  const restores = workflowSteps.filter((step) => /actions\/cache\/restore@/.test(step));
  assert.equal(restores.length, 3);
  for (const step of restores) assert.match(step, /if: inputs\.runner == '(?:ubuntu|macos)' && /);
  assert.match(stepWith(/^      - name: Linux dev packages\n/), /timeout-minutes: 6\n/, "Linux dev packages has its own timeout");
  assert.match(stepWith(/^      - name: Linux dev packages\n/), /if: runner\.os == 'Linux'\n/, "every Ubuntu gets the dev packages");
});

test("the Agent check workflow sends the artifact of a failed command, but not of one that was cancelled or never ran", () => {
  assert.match(stepWith(/^      - name: Run\n/), /^        id: command$/m);
  assert.match(stepWith(/^      - name: Pack the artifact\n/), /^        id: pack\n        if: \$\{\{ !cancelled\(\) && inputs\.artifact != '' && steps\.command\.outcome != 'skipped' \}\}$/m);
  assert.match(stepWith(/actions\/upload-artifact@[^]*name: agent-check-/), /if: \$\{\{ !cancelled\(\) && steps\.pack\.outcome == 'success' \}\}/);
  assert.match(stepWith(/actions\/upload-artifact@[^]*name: \$\{\{ steps\.film\.outputs\.before-name \}\}/), /if: \$\{\{ !cancelled\(\) && steps\.film\.outputs\.before-name != '' \}\}/);
  assert.match(stepWith(/actions\/upload-artifact@[^]*name: \$\{\{ steps\.film\.outputs\.after-name \}\}/), /if: \$\{\{ !cancelled\(\) && steps\.film\.outputs\.after-name != '' \}\}/);
  assert.equal(workflowSteps.filter((step) => /actions\/upload-artifact@/.test(step)).length, 3, "only the command's artifact and a film's two builds are uploaded");
  assert.match(workflowText, /^permissions:\n  contents: read\n\njobs:/m);
});

test("the Agent check workflow sends no artifact at or over its size limit and names the largest parts", () => {
  const pack = stepWith(/^      - name: Pack the artifact\n/);
  assert.match(pack, /AGENT_ARTIFACT_LIMIT_MB: '1024'/);
  const script = pack.slice(pack.indexOf("run: |\n") + 7).replace(/^ {10}/gm, "");
  const folder = join(scratch, "pack-limit");
  mkdirSync(join(folder, "out"), { recursive: true });
  writeFileSync(join(folder, "out", "core"), randomBytes(2 << 20));
  writeFileSync(join(folder, "out", "app.log"), "small\n");
  const run = (limit) => spawnSync("bash", ["--noprofile", "--norc", "-eo", "pipefail", "-c", script], { cwd: folder, env: { PATH: process.env.PATH, RUNNER_OS: "Linux", RUNNER_TEMP: folder, AGENT_ARTIFACT: "out", AGENT_ARTIFACT_LIMIT_MB: limit }, encoding: "utf8" });
  const small = run("3");
  assert.equal(small.status, 0, small.stderr);
  assert.match(execFileSync("tar", ["-tzf", join(folder, "artifact.tgz")], { encoding: "utf8" }), /app\.log/);
  const large = run("2");
  assert.equal(large.status, 1, large.stderr);
  assert.match(large.stdout, /^::error::out packs to 2 MB; the limit is 2 MB\. Its largest parts:$/m);
  assert.match(large.stdout, /\tout\/core$/m);
});

test("on Windows the Agent check workflow unpacks downloads with python and packs artifacts to a POSIX path", () => {
  assert.match(stepWith(/actions\/setup-python@/), /if: runner\.os == 'Windows'/);
  assert.match(stepWith(/unpack-agent-artifacts\.py/), /if \[ "\$RUNNER_OS" = Windows \]; then python_cmd=python; fi/);
  const pack = stepWith(/^      - name: Pack the artifact\n/);
  assert.match(pack, /packed="\$\(cygpath -u "\$RUNNER_TEMP"\)\/artifact\.tgz"/);
  assert.doesNotMatch(pack, /tar -czf "\$RUNNER_TEMP/, "GNU tar reads D:\\a\\_temp as a remote host");
});

test("--host honours the caller's ARDIA_WARM_SEED=0 on the other Mac and seeds its slot target otherwise", { skip: (process.platform !== "darwin" && "APFS clones need macOS") || (!canLock && "needs lockf or flock") }, () => {
  const home = remoteMac("mini7");
  const warmRoot = join(scratch, "warm-for-mini7");
  mkdirSync(join(warmRoot, "test", "debug"), { recursive: true });
  writeFileSync(join(warmRoot, "test", "debug", "lib.rlib"), "warm");
  writeFileSync(join(warmRoot, "test", ".warm-main-sources.json"), "{}\n");
  writeFileSync(join(warmRoot, "test", ".warm-main-relocated.json"), "[]\n");
  writeFileSync(join(warmRoot, "test", ".warm-main.json"), JSON.stringify({ version: 1, profile: "test", sha: "c".repeat(40), startedAtMs: 1, builtAtMs: 2 }));
  const slotTarget = join(home, "ardia", "target", "agent-run-cargo-build-1");
  const optedOut = spawnSync(runScript, ["--host", "mini7", "--", "true"], { cwd: repo, env: env({ ARDIA_WARM_ROOT: warmRoot, ARDIA_WARM_SEED: "0" }), encoding: "utf8", timeout: 60_000 });
  assert.equal(optedOut.status, 0, optedOut.stderr);
  assert.equal(existsSync(join(slotTarget, ".warm-main.json")), false, "ARDIA_WARM_SEED=0 reaches the other Mac");
  const seeded = spawnSync(runScript, ["--host", "mini7", "--", "true"], { cwd: repo, env: env({ ARDIA_WARM_ROOT: warmRoot, ARDIA_WARM_SEED: "1" }), encoding: "utf8", timeout: 60_000 });
  assert.equal(seeded.status, 0, seeded.stderr);
  assert.equal(readFileSync(join(slotTarget, "debug", "lib.rlib"), "utf8"), "warm");
  rmSync(join(slotTarget, ".ardia-disposable"));
  const unseeded = spawnSync(runScript, ["--host", "mini7", "--", "true"], { cwd: repo, env: env({ ARDIA_WARM_ROOT: warmRoot, ARDIA_WARM_SEED: "0" }), encoding: "utf8", timeout: 60_000 });
  assert.equal(unseeded.status, 0, unseeded.stderr);
  assert.equal(existsSync(join(slotTarget, ".ardia-disposable")), true, "a run without seeding still counts as use");
});

test("--host marks a folder that its build made from nothing as disposable, and keeps the build's exit status", { skip: !canLock && "needs lockf or flock" }, () => {
  const target = join(remoteMac("mini-cold"), "ardia", "target", "agent-run-cargo-build-1");
  for (const status of [0, 3]) {
    rmSync(target, { recursive: true, force: true });
    const cold = spawnSync(runScript, ["--host", "mini-cold", "--", "bash", "-c", `mkdir -p "$CARGO_TARGET_DIR/debug"; exit ${status}`], { cwd: repo, env: env(), encoding: "utf8", timeout: 60_000 });
    assert.equal(cold.status, status, cold.stderr);
    const { dev, ino } = statSync(target);
    assert.equal(readFileSync(join(target, ".ardia-disposable"), "utf8"), `${target}\n${dev}:${ino}\n`);
  }
});

const toolHomes = { CARGO_HOME: process.env.CARGO_HOME ?? join(homedir(), ".cargo"), RUSTUP_HOME: process.env.RUSTUP_HOME ?? join(homedir(), ".rustup") };
const toolPath = `${process.env.PATH}:${join(toolHomes.CARGO_HOME, "bin")}:/opt/homebrew/opt/rustup/bin:/opt/homebrew/bin`;
const hasCargo = spawnSync("cargo", ["--version"], { cwd: scratch, env: { ...process.env, ...toolHomes, PATH: toolPath } }).status === 0;
const cargoRequired = Boolean(process.env.CI) && process.platform === "darwin";

function writeSharedCrates(tree, library, program) {
  const crates = join(repo, "shared-crates");
  for (const name of ["library", "program"]) mkdirSync(join(crates, name, "src"), { recursive: true });
  writeFileSync(join(crates, "Cargo.toml"), '[workspace]\nresolver = "2"\nmembers = ["library", "program"]\n');
  writeFileSync(join(crates, "library", "Cargo.toml"), '[package]\nname = "library"\nversion = "0.1.0"\nedition = "2021"\n');
  writeFileSync(join(crates, "program", "Cargo.toml"), '[package]\nname = "program"\nversion = "0.1.0"\nedition = "2021"\n\n[dependencies]\nlibrary = { path = "../library" }\n');
  writeFileSync(join(crates, "library", "src", "lib.rs"), library);
  writeFileSync(join(crates, "program", "src", "main.rs"), program);
  writeFileSync(join(crates, "tree.txt"), tree);
}

function startRemoteCargo(host, command) {
  const child = spawn(runScript, ["--host", host, "--wait", "120", "--", "bash", "-c", command], { cwd: repo, env: env({ ...toolHomes, PATH: `${bin}:${toolPath}` }), stdio: ["ignore", "pipe", "pipe"] });
  const run = { stdout: "", stderr: "" };
  child.stdout.on("data", (chunk) => (run.stdout += chunk));
  child.stderr.on("data", (chunk) => (run.stderr += chunk));
  run.exited = new Promise((resolve) => child.once("close", resolve));
  return run;
}

async function until(ready, what) {
  const deadline = Date.now() + 30_000;
  while (!ready() && Date.now() < deadline) await new Promise((resolve) => setTimeout(resolve, 20));
  assert.ok(ready(), `timed out waiting for ${what()}`);
}

for (const [host, built, danger] of [
  ["mini-stale-pass", "program", "stale pass"],
  ["mini-false-failure", "library", "false failure"],
]) {
  test(`--host builds its own tree after another run built a different one in the slot folder: no ${danger}`, { skip: !canLock ? "needs lockf or flock" : !hasCargo && !cargoRequired && "needs cargo" }, async () => {
    const home = remoteMac(host);
    const runs = join(home, ".cache", "ardia-agent-run");
    const gate = join(scratch, `${host}-gate`);
    const checkedOut = (tree) => existsSync(runs) && readdirSync(runs).some((name) => existsSync(join(runs, name, "job")) && readFileSync(join(runs, name, "tree", "shared-crates", "tree.txt"), "utf8") === tree);
    try {
      writeSharedCrates("A", "pub fn shared() {}\n", 'fn main() { library::shared(); println!("program from tree A"); }\n');
      const first = startRemoteCargo(host, `echo HOLDING; for _ in $(seq 1 1200); do [ -e "${gate}" ] && break; sleep 0.05; done; cargo build --offline --manifest-path shared-crates/Cargo.toml -p ${built}`);
      await until(() => first.stdout.includes("HOLDING"), () => `tree A to hold the slot: ${first.stderr}`);
      writeSharedCrates("B", 'pub fn shared() {}\npub fn added() -> &\'static str { "program from tree B" }\n', 'fn main() { library::shared(); println!("{}", library::added()); }\n');
      const second = startRemoteCargo(host, "cargo run --offline --manifest-path shared-crates/Cargo.toml -p program");
      await until(() => checkedOut("B"), () => `tree B's checkout: ${second.stderr}`);
      writeFileSync(gate, "");
      assert.equal(await first.exited, 0, first.stderr);
      assert.equal(await second.exited, 0, second.stderr);
      assert.match(second.stdout, /^program from tree B$/m, "the function only tree B has was built and called");
      assert.doesNotMatch(second.stdout, /tree A/);
    } finally {
      writeFileSync(gate, "");
      rmSync(join(repo, "shared-crates"), { recursive: true, force: true });
    }
  });
}

test("--host stops instead of building when it can't mark its sources as new", { skip: !canLock && "needs lockf or flock" }, () => {
  remoteMac("mini-no-touch");
  const broken = join(scratch, "broken-touch");
  mkdirSync(broken);
  writeFileSync(join(broken, "touch"), '#!/bin/sh\n[ "$1" = -h ] && exit 1\nexec /usr/bin/touch "$@"\n');
  chmodSync(join(broken, "touch"), 0o755);
  mkdirSync(join(remotes, "mini-no-touch", ".cargo"), { recursive: true });
  symlinkSync(broken, join(remotes, "mini-no-touch", ".cargo", "bin"));
  const result = spawnSync(runScript, ["--host", "mini-no-touch", "--", "echo", "BUILT"], { cwd: repo, env: env(), encoding: "utf8", timeout: 60_000 });
  assert.equal(result.status, 70, result.stderr);
  assert.match(result.stderr, /couldn't mark this checkout's sources as new/);
  assert.doesNotMatch(result.stdout, /BUILT/);
});

test("a CI run waits for the release lane before it pushes or dispatches anything", { skip: !canLock && "needs lockf or flock" }, () => {
  const lane = join(repo, "scripts/dev/agent", "ci-lane");
  const seen = join(scratch, "lane-seen");
  const ghBefore = logSize(ghLog);
  writeFileSync(lane, `#!/bin/bash\n[ "$1" = wait ] || exit 9\ngit ls-remote origin "refs/heads/agent-check/*" > "${seen}"\nwc -c < "${ghLog}" >> "${seen}"\n`);
  chmodSync(lane, 0o755);
  try {
    const result = spawnSync(runScript, ["--ci", "--", "true"], { cwd: repo, env: env({ FAKE_GH_SIGNED_IN: "1", FAKE_GH_CONCLUSION: "success" }), encoding: "utf8", timeout: 60_000 });
    assert.equal(result.status, 0, result.stderr);
    const log = logTail(ghLog, ghBefore);
    assert.match(log, /dispatches/);
    const before = Number(readFileSync(seen, "utf8").trim().split("\n").at(-1)) - ghBefore;
    assert.doesNotMatch(log.slice(0, before), /dispatches/);
    assert.doesNotMatch(readFileSync(seen, "utf8"), /agent-check/);
  } finally {
    rmSync(lane, { force: true });
  }
});

function privateWork(t, name) {
  const checkout = join(scratch, name);
  git("worktree", "add", "-q", "-b", name, checkout, "origin/main");
  t.after(() => git("worktree", "remove", "--force", checkout));
  const inside = (...args) => execFileSync("git", ["-C", checkout, ...author, ...args], { encoding: "utf8" }).trim();
  const run = (args = ["--ci", "--", "true"], cwd = checkout) => {
    const ghBefore = logSize(ghLog);
    const pushes = join(scratch, `${name}-pushes`);
    rmSync(pushes, { force: true });
    const hook = join(origin, "hooks", "post-receive");
    writeFileSync(hook, `#!/bin/sh\ncat >> "${pushes}"\n`);
    chmodSync(hook, 0o755);
    const result = spawnSync(join(checkout, "scripts/dev/agent", "run"), args, { cwd, env: env({ FAKE_GH_SIGNED_IN: "1", FAKE_GH_CONCLUSION: "success" }), encoding: "utf8", timeout: 60_000 });
    rmSync(hook, { force: true });
    return { ...result, pushed: logTail(pushes, 0), dispatched: /dispatches/.test(logTail(ghLog, ghBefore)) };
  };
  return { checkout, inside, run };
}

function assertRefused(result, reason) {
  assert.equal(result.status, 65, result.stderr);
  assert.match(result.stderr, reason);
  assert.match(result.stderr, /clean worktree .*--host/);
  assert.equal(result.pushed, "", "nothing reached origin");
  assert.equal(result.dispatched, false, "no CI run started");
}

test("a file named PRIVATE anywhere in the worktree keeps it from CI, ignored or not", { skip: !canLock && "needs lockf or flock" }, (t) => {
  const { checkout, inside, run } = privateWork(t, "private-file");
  const folder = join(checkout, "crates", "ui", "src");
  for (const [marker, cwd] of [["PRIVATE", checkout], ["PRIVATE", folder], ["crates/PRIVATE", folder], ["crates/ui/src/PRIVATE", checkout]]) {
    writeFileSync(join(checkout, marker), "");
    assertRefused(run(undefined, cwd), new RegExp(`^run: +file ${marker}$`, "m"));
    rmSync(join(checkout, marker));
  }
  writeFileSync(join(checkout, ".gitignore"), "/target\nPRIVATE\n");
  writeFileSync(join(checkout, "crates", "PRIVATE"), "");
  assert.equal(inside("check-ignore", "crates/PRIVATE"), "crates/PRIVATE");
  assertRefused(run(), /^run: +file crates\/PRIVATE$/m);
  rmSync(join(checkout, "crates", "PRIVATE"));
  mkdirSync(join(checkout, "target"));
  writeFileSync(join(checkout, "target", "PRIVATE"), "");
  assertRefused(run(), /^run: +file target\/PRIVATE$/m);
  rmSync(join(checkout, "target", "PRIVATE"));
  const passed = run();
  assert.equal(passed.status, 0, passed.stderr);
  assert.match(passed.pushed, /refs\/heads\/agent-check\//, "the same worktree goes to CI without the file");
});

test("a file named PRIVATE in the main checkout above a nested worktree keeps it from CI", { skip: !canLock && "needs lockf or flock" }, (t) => {
  const { run } = privateWork(t, join("repo", "target", "nested"));
  const marker = join(repo, "target", "PRIVATE");
  t.after(() => rmSync(marker, { force: true }));
  writeFileSync(marker, "");
  assertRefused(run(), new RegExp(`^run: +file ${marker}$`, "m"));
});

test("a commit that isn't on origin with a line starting with Private: keeps the worktree from CI", { skip: !canLock && "needs lockf or flock" }, (t) => {
  const { inside, run } = privateWork(t, "private-commit");
  inside("commit", "-q", "--allow-empty", "-m", "Not marked", "-m", "This mentions Private: in the middle of a line");
  assert.equal(run().status, 0);
  inside("commit", "-q", "--allow-empty", "-m", "Plain subject", "-m", "Private: words that stay here");
  const marked = inside("rev-parse", "--short", "HEAD");
  inside("commit", "-q", "--allow-empty", "-m", "A later commit");
  const refused = run();
  assertRefused(refused, new RegExp(`^run: +commit ${marked} `, "m"));
  assert.doesNotMatch(refused.stderr, /words that stay here/);
  inside("push", "-q", "origin", "HEAD:refs/heads/already-public");
  t.after(() => git("push", "-q", "origin", "--delete", "already-public"));
  assert.equal(run().status, 0, "a commit that is already on origin gives nothing new away");
});

test("private work still runs on another Mac with --host", { skip: !canLock && "needs lockf or flock" }, (t) => {
  const { checkout, run } = privateWork(t, "private-host");
  remoteMac("mini-private");
  writeFileSync(join(checkout, "PRIVATE"), "");
  const result = run(["--host", "mini-private", "--", "bash", "-c", "exit 4"]);
  assert.equal(result.status, 4, result.stderr);
  assert.equal(result.pushed, "");
  assert.equal(result.dispatched, false);
});

test("before the push it lists the uncommitted files it publishes, in one short block", { skip: !canLock && "needs lockf or flock" }, (t) => {
  const { checkout, inside, run } = privateWork(t, "public-list");
  const clean = run();
  assert.equal(clean.status, 0, clean.stderr);
  assert.doesNotMatch(clean.stderr, /about to publish/);
  inside("commit", "-q", "--allow-empty", "-m", "Local only");
  writeFileSync(join(checkout, "Cargo.toml"), "[workspace]\nmembers = []\n");
  writeFileSync(join(checkout, "notes.txt"), "new\n");
  const few = run();
  assert.match(few.stderr, /about to publish on agent-check\/\S+ \(uncommitted files: 2, commits that aren't on origin: 1\)\nrun: +M\tCargo\.toml\nrun: +A\tnotes\.txt\n/);
  for (let i = 0; i < 30; i++) writeFileSync(join(checkout, `many-${i}.txt`), "new\n");
  const many = run();
  assert.match(many.stderr, /\(uncommitted files: 32,/);
  assert.equal(many.stderr.match(/^run: +[AM]\t/gm).length, 20);
  assert.match(many.stderr, /^run: +and 12 more$/m);
});

test("--help says what keeps a run from the public branch", () => {
  const { stdout } = spawnSync(runScript, ["--help"], { cwd: repo, env: env(), encoding: "utf8", timeout: 10_000 });
  assert.match(stdout, /stops with 65 when a file named PRIVATE/);
  assert.match(stdout, /message line starting with "Private:"/);
});

test("the original agent and check paths resolve touched crates before dispatch", (t) => {
  const alias = join(repo, "scripts/agent");
  symlinkSync("dev/agent", alias);
  t.after(() => rmSync(alias));
  const before = logSize(ghLog);
  const result = spawnSync(join(alias, "run"), ["--ci", "--", "scripts/gpui-checks.sh", "--touched", "fmt"], {
    cwd: repo,
    env: env({ FAKE_GH_SIGNED_IN: "1", FAKE_GH_CONCLUSION: "success" }),
    encoding: "utf8",
    timeout: 60_000,
  });
  assert.equal(result.status, 0, result.stderr);
  const dispatch = logTail(ghLog, before).split("\n").find((line) => line.includes("dispatches"));
  assert.match(dispatch, /workflows\/agent-check\.yml\/dispatches .*inputs\[command\]=scripts\/check\.sh --crates \S+ fmt/);
  assert.doesNotMatch(dispatch, /inputs\[task\]/);
});
