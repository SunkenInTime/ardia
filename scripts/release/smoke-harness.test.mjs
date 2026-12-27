import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { once } from "node:events";
import { writeFileSync, readFileSync, chmodSync, mkdirSync } from "node:fs";
import { join, dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";
import { testFolder } from "../lib/test-folder.mjs";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const harness = join(root, ".claude/skills/release/scripts/lib/harness.sh");
const onMac = process.platform === "darwin";

function stubs(dir, openBody) {
  const bin = join(dir, "bin");
  mkdirSync(bin, { recursive: true });
  writeFileSync(join(bin, "open"), `#!/bin/sh\nprintf '%s\\n' "$*" >> ${JSON.stringify(join(dir, "open.args"))}\n${openBody}\n`);
  writeFileSync(join(bin, "pgrep"), "#!/bin/sh\nexit 1\n");
  for (const name of ["open", "pgrep"]) chmodSync(join(bin, name), 0o755);
  return bin;
}

function openUntilSeen(dir, bin, extra = "", more = {}) {
  const requests = join(dir, "requests.log");
  const output = join(dir, "app.log");
  const result = spawnSync(
    "bash",
    ["-c", `set -euo pipefail; enable -n kill; . ${JSON.stringify(harness)}; seen="$(open_until_seen /Apps/Test.app ${JSON.stringify(join(dir, "home"))} http://127.0.0.1:1/set /set ${JSON.stringify(requests)} ${JSON.stringify(output)} /usr/bin/true ${extra})"; echo "after: $seen"`],
    { encoding: "utf8", env: { ...process.env, PATH: `${bin}:${process.env.PATH}`, OPEN_UNTIL_SEEN_SECONDS: "2", REQUESTS: requests, ...more } },
  );
  return { ...result, output };
}

test("a page that never loads leaves the caller running, with a note, instead of ending a pipefail script", () => {
  const dir = testFolder("smoke-harness-");
  const result = openUntilSeen(dir, stubs(dir, "exit 0"));
  assert.equal(result.status, 0, result.stderr);
  assert.equal(result.stdout.trim(), "after:");
  assert.match(readFileSync(result.output, "utf8"), /no process of \/Apps\/Test\.app was running when the wait ended/);
  const args = readFileSync(join(dir, "open.args"), "utf8");
  assert.match(args, /-n -g -a \/Apps\/Test\.app --stdout .*app\.log --stderr .*app\.log --env HOME=.*home --env CFFIXED_USER_HOME=.*home --env ARDIA_BACKGROUND=1 http:\/\/127\.0\.0\.1:1\/set/);
});

test("a page that loads is returned with its cookies", () => {
  const dir = testFolder("smoke-harness-");
  const result = openUntilSeen(dir, stubs(dir, 'printf "/set cookie=a=1\\n/seen/set cookie=a=1\\n" >> "$REQUESTS"'));
  assert.equal(result.status, 0, result.stderr);
  assert.equal(result.stdout.trim(), "after: /set cookie=a=1");
});

test("an app that must also ask its update feed isn't quit before it did", () => {
  const dir = testFolder("smoke-harness-");
  const bin = stubs(dir, '{ printf "/set cookie=a=1\\n/seen/set cookie=a=1\\n" >> "$REQUESTS"; sleep 1.5; printf "/gpui/appcast.xml asked\\n" >> "$REQUESTS"; } >/dev/null 2>&1 &');
  writeFileSync(join(bin, "pgrep"), `#!/bin/sh\ncp "$REQUESTS" ${JSON.stringify(join(dir, "at-quit.log"))}\nexit 1\n`);
  const result = openUntilSeen(dir, bin, "", { OPEN_UNTIL_ALSO_ASKED: "/gpui/appcast.xml", OPEN_UNTIL_ALSO_ASKED_SECONDS: "20" });
  assert.equal(result.status, 0, result.stderr);
  assert.equal(result.stdout.trim(), "after: /set cookie=a=1");
  assert.match(readFileSync(join(dir, "at-quit.log"), "utf8"), /^\/gpui\/appcast\.xml asked$/m);
});

test("an app that never asks its update feed is quit after the wait, and the page still counts", () => {
  const dir = testFolder("smoke-harness-");
  const result = openUntilSeen(dir, stubs(dir, 'printf "/set cookie=a=1\\n/seen/set cookie=a=1\\n" >> "$REQUESTS"'), "", { OPEN_UNTIL_ALSO_ASKED: "/gpui/appcast.xml", OPEN_UNTIL_ALSO_ASKED_SECONDS: "1" });
  assert.equal(result.status, 0, result.stderr);
  assert.equal(result.stdout.trim(), "after: /set cookie=a=1");
});

test("an open that fails is written down for the report", () => {
  const dir = testFolder("smoke-harness-");
  const result = openUntilSeen(dir, stubs(dir, "exit 7"));
  assert.equal(result.status, 0, result.stderr);
  assert.match(readFileSync(result.output, "utf8"), /open -a \/Apps\/Test\.app failed with exit 7/);
});

test("explain_launch prints the app's own output and the crash reports since the start", { skip: !onMac && "needs BSD stat" }, () => {
  const dir = testFolder("smoke-harness-");
  const home = join(dir, "home");
  const reports = join(home, "Library/Logs/DiagnosticReports");
  mkdirSync(reports, { recursive: true });
  writeFileSync(join(reports, "Ardia-2026-11-30-001.ips"), '{"exception":"EXC_CRASH (SIGKILL (Code Signature Invalid))"}');
  writeFileSync(join(dir, "app.log"), "line one\nTermination Reason: CODESIGNING\n");
  const result = spawnSync("bash", ["-c", `set -euo pipefail; . ${JSON.stringify(harness)}; explain_launch ${JSON.stringify(join(dir, "app.log"))} 0 Ardia`], {
    encoding: "utf8",
    env: { ...process.env, HOME: home, EXPLAIN_LAUNCH_SYSTEM_LOG: "0" },
  });
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stdout, /app: Termination Reason: CODESIGNING/);
  assert.match(result.stdout, /crash report Ardia-2026-11-30-001\.ips/);
  assert.match(result.stdout, /Code Signature Invalid/);
});

test("extra KEY=VALUE arguments reach the app as its environment", () => {
  const dir = testFolder("smoke-harness-");
  const result = openUntilSeen(dir, stubs(dir, "exit 0"), "ARDIA_UPDATE_FEED=http://127.0.0.1:1/appcast.xml");
  assert.equal(result.status, 0, result.stderr);
  assert.match(readFileSync(join(dir, "open.args"), "utf8"), /--env ARDIA_BACKGROUND=1 --env ARDIA_UPDATE_FEED=http:\/\/127\.0\.0\.1:1\/appcast\.xml http:\/\/127\.0\.0\.1:1\/set/);
});

test("a page that doesn't load while the app runs records where its main thread was", () => {
  const dir = testFolder("smoke-harness-");
  const bin = stubs(dir, "exit 0");
  writeFileSync(join(bin, "pgrep"), "#!/bin/sh\necho 4242\n");
  writeFileSync(join(bin, "sample"), `#!/bin/sh\nout=""\nwhile [ $# -gt 0 ]; do [ "$1" = -file ] && out="$2"; shift; done\nprintf 'Analysis of sampling\\nCall graph:\\n    2 Thread_1   DispatchQueue_1: com.apple.main-thread\\n    + 2 SecKeychainItemCopyContent\\n    2 Thread_2\\n    + 2 other\\n' > "$out"\n`);
  writeFileSync(join(bin, "kill"), `#!/bin/sh\nprintf '%s\\n' "$*" >> ${JSON.stringify(join(dir, "kill.args"))}\nexit 1\n`);
  for (const name of ["pgrep", "sample", "kill"]) chmodSync(join(bin, name), 0o755);
  const result = openUntilSeen(dir, bin);
  assert.equal(result.status, 0, result.stderr);
  const log = readFileSync(result.output, "utf8");
  assert.match(log, /the page didn't load; where process 4242's main thread was:/);
  assert.match(log, /SecKeychainItemCopyContent/);
  assert.doesNotMatch(log, /other/);
  assert.equal(readFileSync(join(dir, "kill.args"), "utf8"), "-0 4242\n-0 4242\n");
});

test("with no home given, the app runs in the user's own home", () => {
  const dir = testFolder("smoke-harness-");
  const bin = stubs(dir, "exit 0");
  const result = spawnSync("bash", ["-c", `set -euo pipefail; . ${JSON.stringify(harness)}; open_until_seen /Apps/Test.app "" http://127.0.0.1:1/set /set ${JSON.stringify(join(dir, "requests.log"))} ${JSON.stringify(join(dir, "app.log"))} /usr/bin/true X=1 >/dev/null`], {
    encoding: "utf8",
    env: { ...process.env, PATH: `${bin}:${process.env.PATH}`, OPEN_UNTIL_SEEN_SECONDS: "1" },
  });
  assert.equal(result.status, 0, result.stderr);
  const args = readFileSync(join(dir, "open.args"), "utf8");
  assert.doesNotMatch(args, /HOME=/);
  assert.match(args, /--env ARDIA_BACKGROUND=1 --env X=1 http:\/\/127\.0\.0\.1:1\/set/);
});

test("a build left running in the work folder is ended before the next one starts, also when ps is silent (#18484)", async (t) => {
  const dir = testFolder("smoke-harness-");
  const bin = join(dir, "bin");
  mkdirSync(bin);
  writeFileSync(join(bin, "ps"), "#!/bin/sh\nexit 1\n", { mode: 0o755 });
  const start = (folder) => {
    mkdirSync(folder, { recursive: true });
    const child = spawn(process.execPath, ["-e", "console.log('up'); setInterval(() => {}, 1000)"], { argv0: join(folder, "Ardia"), stdio: ["ignore", "pipe", "ignore"] });
    t.after(() => child.kill("SIGKILL"));
    return new Promise((up) => child.stdout.once("data", () => up(child)));
  };
  const work = join(dir, "ac[ci]+(1).x{2}");
  const [left, other] = await Promise.all([start(join(work, "new")), start(join(dir, "acc1.x2/new"))]);
  const ended = once(left, "exit", { signal: AbortSignal.timeout(20_000) }).then(([, signal]) => signal, () => "still running after 20 s");
  const run = spawnSync("bash", ["-c", `set -euo pipefail; . ${JSON.stringify(harness)}; end_leftovers ${JSON.stringify(work)}; echo next`], { encoding: "utf8", env: { ...process.env, PATH: `${bin}:${process.env.PATH}` }, timeout: 30_000 });
  assert.equal(run.stdout.trim(), "next", run.stderr);
  assert.equal(await ended, "SIGKILL");
  assert.equal(other.exitCode ?? other.signalCode, null, "another folder's build keeps running");
  for (const name of ["pkill", "sleep"]) writeFileSync(join(bin, name), `#!/bin/sh\nexit ${name === "pkill" ? 3 : 0}\n`, { mode: 0o755 });
  const unsure = spawnSync("bash", ["-c", `. ${JSON.stringify(harness)}; end_leftovers ${JSON.stringify(work)} && echo next`], { encoding: "utf8", env: { ...process.env, PATH: `${bin}:${process.env.PATH}` }, timeout: 30_000 });
  assert.match(unsure.stdout, /^FAIL {2}a build from .* may still be running \(pkill exit 3\), so the next one must not start on its data\n$/);
  const script = readFileSync(join(root, ".claude/skills/release/scripts/carryover.sh"), "utf8");
  for (const name of ["gpui-update-carryover.mjs", "gpui-carryover.mjs"]) {
    const line = script.split("\n").find((text) => text.includes(`node "$here/${name}"`));
    assert.match(line, /\|\| \{.*end_leftovers "\$work" \|\| exit 1/, name);
  }
});
