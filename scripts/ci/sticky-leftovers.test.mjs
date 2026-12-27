import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { requirePackage } from "../lib/packages.cjs";

const YAML = requirePackage("yaml");
const REPO = fileURLToPath(new URL("../../", import.meta.url));
const SCRIPT = join(REPO, "scripts/ci/gpui-linux-sticky.sh");
const steps = (file) => Object.values(YAML.parse(readFileSync(join(REPO, ".github/workflows", file), "utf8")).jobs).flatMap((job) => job.steps ?? []);

const HOLDERS = {
  "an open file": 'exec 9>"$DISK/log"; echo ready; read -r _',
  "its folder": 'cd "$DISK"; echo ready; read -r _',
  "only a loaded library": 'lib=$(/sbin/ldconfig -p | sed -n "s/.*libm\\.so\\.6 .* => //p" | head -1); cp "$lib" "$DISK/libm.so.6"; LD_PRELOAD="$DISK/libm.so.6" exec bash --norc -c "echo ready; read -r _"',
  "an open file, ignoring SIGTERM": 'trap "" TERM; exec 9>"$DISK/log"; echo ready; read -r _',
};

const MAPS = `python3 -I -c 'import mmap, os, sys
file = os.open(sys.argv[1], os.O_RDONLY)
held = mmap.mmap(file, 0, prot=mmap.PROT_READ)
print("ready", flush=True)
sys.stdin.read()' "$DISK/lib.so"`;

const setUp = (t) => {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), "sticky-leftovers-")));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const disk = join(dir, "disk");
  mkdirSync(disk);
  writeFileSync(join(dir, "findmnt"), "#!/bin/bash\nexit 0\n", { mode: 0o755 });
  writeFileSync(join(dir, "sudo"), `#!/bin/bash
if [ "$1" != umount ]; then exec "$@"; fi
echo umount >> "$CALLS"
for pid in $HELD; do
  if kill -0 "$pid" 2>/dev/null; then echo "umount: target is busy." >&2; exit 32; fi
done
`, { mode: 0o755 });
  return { dir, disk };
};

const hold = async (t, script, disk) => {
  const child = spawn("bash", ["--norc", "-c", script], { env: { PATH: process.env.PATH, DISK: disk }, stdio: ["pipe", "pipe", "inherit"] });
  t.after(() => child.kill("SIGKILL"));
  const ended = new Promise((done) => child.on("exit", (_, signal) => done(signal)));
  await new Promise((ready) => child.stdout.once("data", ready));
  return { child, ended };
};

const discard = async (dir, disk, held, ...mode) => {
  const run = spawn("bash", ["--norc", SCRIPT, "discard", disk, ...mode], {
    env: { PATH: `${dir}:${process.env.PATH}`, RUNNER_TEMP: dir, CALLS: join(dir, "calls"), HELD: held.map(({ child }) => child.pid).join(" ") },
  });
  let said = "";
  for (const stream of [run.stdout, run.stderr]) stream.on("data", (text) => (said += text));
  const status = await new Promise((done) => run.on("close", done));
  return { status, said, calls: readFileSync(join(dir, "calls"), "utf8").trim().split("\n").length };
};

const linux = { skip: process.platform === "linux" ? false : "needs /proc" };

for (const [what, script] of Object.entries(HOLDERS)) {
  test(`an agent run stops a leftover process that keeps ${what} on the build disk, and no other`, linux, async (t) => {
    const { dir, disk } = setUp(t);
    const elsewhere = join(dir, "disk-of-somebody-else");
    mkdirSync(elsewhere);
    const holder = await hold(t, script, disk);
    const other = await hold(t, HOLDERS["an open file"], elsewhere);
    const lookalike = join(dir, "notes ") + disk;
    mkdirSync(lookalike, { recursive: true });
    writeFileSync(join(lookalike, "lib.so"), "mapped");
    const maps = await hold(t, MAPS, lookalike);
    const { status, said, calls } = await discard(dir, disk, [holder], "stop-leftovers");
    assert.equal(status, 0, said);
    assert.equal(calls, 2);
    assert.match(said, new RegExp(`::warning::.*build disk[\\s\\S]*\\b${holder.child.pid} bash`));
    assert.equal(await holder.ended, what.includes("ignoring") ? "SIGKILL" : "SIGTERM");
    for (const { child } of [other, maps]) assert.equal(child.exitCode ?? child.signalCode, null);
  });
}

test("a disk that stays busy still fails the run", linux, async (t) => {
  const { dir, disk } = setUp(t);
  const other = await hold(t, 'echo ready; read -r _', disk);
  const { status, calls } = await discard(dir, disk, [other], "stop-leftovers");
  assert.deepEqual([status, calls], [32, 2]);
  assert.equal(other.child.exitCode ?? other.child.signalCode, null);
});

test("a disk nobody uses is unmounted at the first try, without a warning", linux, async (t) => {
  const { dir, disk } = setUp(t);
  const { status, said, calls } = await discard(dir, disk, [], "stop-leftovers");
  assert.deepEqual([status, said, calls], [0, "", 1]);
});

test("only agent runs stop leftovers; the other workflows fail on them", linux, async (t) => {
  const { dir, disk } = setUp(t);
  const holder = await hold(t, HOLDERS["an open file"], disk);
  const { status, calls } = await discard(dir, disk, [holder]);
  assert.deepEqual([status, calls], [32, 1]);
  assert.equal(holder.child.exitCode ?? holder.child.signalCode, null);
});

test("the agent workflow asks for it, and no other workflow does", () => {
  const discards = (file) => steps(file).filter((step) => /gpui-linux-sticky\.sh (start-)?discard/.test(step.run ?? "")).map((step) => step.run);
  assert.deepEqual(discards("agent-check.yml"), [".agent-check-tools/scripts/ci/gpui-linux-sticky.sh discard /home/runner/.gpui-cache/linux stop-leftovers"]);
  for (const file of ["gpui.yml", "linux.yml", "mobile-core.yml"]) {
    assert.ok(discards(file).length > 0, file);
    assert.doesNotMatch(discards(file).join("\n"), /stop-leftovers/, file);
  }
  assert.ok(existsSync(SCRIPT) && spawnSync("bash", ["-n", SCRIPT]).status === 0);
});
