import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { spawnSync } from "node:child_process";
import { chmodSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import "../lib/scratch-git.mjs";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const gateScript = ".agents/skills/release/scripts/nightly-gate.sh";
const version = "0.9.1-nightly.2";
const previous = "0.9.1-nightly.1";
const controlBytes = "full control dmg ".repeat(64);

const fakeGh = `#!/usr/bin/env bash
printf 'gh %s\\n' "$*" >> "$FAKE_LOG"
if [ "$1" = api ]; then
  while [ $# -gt 0 ]; do [ "$1" = --jq ] && filter="$2"; shift; done
  jq -r "$filter" <<<"$FAKE_RELEASES"
  exit
fi
[ "$1 $2" = "release download" ] || exit 1
out="" into="" pattern=""
while [ $# -gt 0 ]; do
  case "$1" in
    -O) out="$2"; shift 2 ;;
    -D) into="$2"; shift 2 ;;
    -p) pattern="$2"; shift 2 ;;
    *) shift ;;
  esac
done
[ -n "$out" ] || out="$into/$pattern"
case "$FAKE_GH" in
  partial) printf 'half a dmg' > "$out"; exit 1 ;;
  empty) : > "$out"; exit 0 ;;
  ok) printf '%s' "$FAKE_CONTROL" > "$out"; exit 0 ;;
  *) exit 1 ;;
esac
`;

const fakeSsh = `#!/usr/bin/env bash
host="$1"
shift
script="$(cat)"
printf 'ssh %s\\n' "$host" >> "$FAKE_LOG"
if [[ "$script" == *"nohup zsh"* ]]; then
  dir="$4"
  printf 'launched %s\\n' "$(cat "$dir/control.dmg")" >> "$FAKE_LOG"
  printf 'gate: pass (fake)\\n' > "$dir/gate.log"
  printf '0\\n' > "$dir/status"
  exit 0
fi
HOME="$FAKE_REMOTE" "$@" <<<"$script"
`;

const fakeRsync = `#!/usr/bin/env bash
args=()
for arg in "$@"; do case "$arg" in -*) ;; *) args+=("$arg") ;; esac; done
dest="\${args[\${#args[@]}-1]}"
dest="$FAKE_REMOTE/\${dest#*:}"
for arg in "$@"; do [ "$arg" = -R ] && { mkdir -p "$dest"; exit 0; }; done
mkdir -p "$(dirname "$dest")"
cp "\${args[0]}" "$dest"
`;

function rig() {
  const dir = mkdtempSync(join(tmpdir(), "nightly-gate-"));
  const repo = join(dir, "repo");
  const bin = join(dir, "bin");
  const remote = join(dir, "remote");
  mkdirSync(join(repo, dirname(gateScript)), { recursive: true });
  copyFileSync(join(root, gateScript), join(repo, gateScript));
  spawnSync("git", ["init", "-q", repo]);
  mkdirSync(bin);
  mkdirSync(remote);
  for (const [name, body] of [["gh", fakeGh], ["ssh", fakeSsh], ["rsync", fakeRsync]]) {
    writeFileSync(join(bin, name), body);
    chmodSync(join(bin, name), 0o755);
  }
  const candidate = join(dir, `Ardia-${version}.dmg`);
  writeFileSync(candidate, "candidate dmg");
  const log = join(dir, "calls.log");
  writeFileSync(log, "");
  const controlDir = join(repo, "dist", `${version}-gate`, "control");
  const run = (gh, extra = [], env = {}) =>
    spawnSync("bash", [join(repo, gateScript), version, "--dmg", candidate, ...(env.FAKE_RELEASES ? [] : ["--previous", previous]), ...extra], {
      encoding: "utf8",
      env: { ...process.env, PATH: `${bin}:${process.env.PATH}`, FAKE_GH: gh, FAKE_LOG: log, FAKE_REMOTE: remote, FAKE_CONTROL: controlBytes, NIGHTLY_GATE_DEADLINE: "5", ...env },
    });
  const calls = () => readFileSync(log, "utf8");
  const key = () => {
    const dmgSha = createHash("sha256").update(readFileSync(candidate)).digest("hex");
    return createHash("sha256").update(`${version}:${dmgSha}:${previous}`).digest("hex").slice(0, 6);
  };
  const saveRemoteAttempt = (files) => {
    const base = join(remote, "ardia-scratch", "ng", key());
    const attempt = join(base, "a0001");
    mkdirSync(attempt, { recursive: true });
    for (const [name, body] of Object.entries(files)) writeFileSync(join(attempt, name), body);
    symlinkSync(attempt, join(base, "current"));
    return attempt;
  };
  return { dir, run, calls, controlDir, saveRemoteAttempt, cleanup: () => rmSync(dir, { recursive: true, force: true }) };
}

test("an interrupted control download leaves no cached DMG, and the retry downloads it again", (t) => {
  const r = rig();
  t.after(r.cleanup);
  const failed = r.run("partial");
  assert.equal(failed.status, 10, failed.stderr);
  assert.match(failed.stderr, /couldn't download v0\.9\.1-nightly\.1's DMG/);
  assert.deepEqual(existsSync(r.controlDir) ? readdirSync(r.controlDir) : [], []);
  assert.doesNotMatch(r.calls(), /launched/);
  const retried = r.run("ok");
  assert.equal(retried.status, 0, retried.stderr);
  assert.equal(r.calls().match(/gh release download/g).length, 2);
  assert.match(r.calls(), new RegExp(`launched ${controlBytes}`));
  assert.deepEqual(readdirSync(r.controlDir), [`Ardia-${previous}.dmg`]);
  assert.equal(readFileSync(join(r.controlDir, `Ardia-${previous}.dmg`), "utf8"), controlBytes);
});

test("a control download that succeeds with an empty file is refused and not cached", (t) => {
  const r = rig();
  t.after(r.cleanup);
  const failed = r.run("empty");
  assert.equal(failed.status, 10, failed.stderr);
  assert.deepEqual(existsSync(r.controlDir) ? readdirSync(r.controlDir) : [], []);
  assert.doesNotMatch(r.calls(), /launched/);
});

test("a saved pass on the bench Mac is reused offline without downloading the control", (t) => {
  const r = rig();
  t.after(r.cleanup);
  r.saveRemoteAttempt({ status: "0\n", "gate.log": "gate: pass (saved)\n" });
  const reused = r.run("offline");
  assert.equal(reused.status, 0, reused.stderr);
  assert.match(reused.stdout, /gate: pass \(saved\)/);
  assert.doesNotMatch(r.calls(), /^gh /m);
  assert.equal(existsSync(r.controlDir), false);
});

test("a gate still running on the bench Mac is attached offline without downloading the control", (t) => {
  const r = rig();
  t.after(r.cleanup);
  r.saveRemoteAttempt({ "runner.pid": `${process.pid}\n`, "gate.log": "round 1 running\n" });
  const attached = r.run("offline", [], { NIGHTLY_GATE_DEADLINE: "0" });
  assert.equal(attached.status, 76, attached.stderr);
  assert.match(attached.stdout, /already running on mini; reading it/);
  assert.match(attached.stdout, /round 1 running/);
  assert.doesNotMatch(r.calls(), /^gh /m);
  assert.equal(existsSync(r.controlDir), false);
});

test("without --previous the control is the desktop nightly published last, in whatever order GitHub lists them", (t) => {
  const r = rig();
  t.after(r.cleanup);
  const release = (tag_name, published_at, draft = false) => ({ tag_name, published_at, draft });
  const listed = [
    release("android-v1.0.3-nightly.2", "2026-12-25T00:00:00Z"),
    release("v0.9.1-nightly.9", "2026-12-23T05:40:13Z"),
    release("v0.9.1-nightly.10", "2026-12-23T20:48:39Z"),
    release("v0.9.1", "2026-12-24T00:00:00Z"),
    release("v0.9.1-nightly.11", null, true),
    release(`v${version}`, "2026-12-26T00:00:00Z"),
  ];
  const ran = r.run("ok", [], { FAKE_RELEASES: JSON.stringify(listed) });
  assert.equal(ran.status, 0, ran.stderr);
  assert.deepEqual(readdirSync(r.controlDir), ["Ardia-0.9.1-nightly.10.dmg"]);
});
