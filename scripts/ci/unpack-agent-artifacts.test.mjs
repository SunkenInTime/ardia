import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, lstatSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, readlinkSync, renameSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { requirePackage } from "../lib/packages.cjs";
import { STUCK } from "../lib/stuck.mjs";

const YAML = requirePackage("yaml");
const ROOT = fileURLToPath(new URL("../..", import.meta.url));
const { steps } = YAML.parse(readFileSync(join(ROOT, ".github/workflows/agent-check.yml"), "utf8"), { merge: true }).jobs.run;
const at = (name) => steps.findIndex((step) => step.name === name);
const unpack = steps[at("Unpack artifacts of other agent checks")];
const windows = process.platform === "win32";
const filters = spawnSync(windows ? "python" : "python3", ["-I", "-c", "import tarfile; tarfile.data_filter"]).status === 0;
const real = { skip: !filters && !process.env.CI && "this Python is older than tarfile's safe filter" };

const temp = mkdtempSync(join(tmpdir(), "unpack-agent-artifacts-"));
test.after(() => rmSync(temp, { recursive: true, force: true }));
symlinkSync(ROOT, join(temp, ".agent-check-tools"), "junction");

const write = (path, text, mode = 0o644) => {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, text, { mode });
};
const runner = (t) => {
  const dir = mkdtempSync(join(temp, "runner-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  return dir;
};
const downloaded = (dir, name) => join(dir, "agent-downloads", name);
const WITHOUT_LINKS = `import os, runpy, sys
def refuse(*_, **__): raise OSError("no privilege to make links")
os.symlink = refuse
sys.argv = sys.argv[1:]
runpy.run_path(sys.argv[0], run_name="__main__")`;
function run(dir, limit = unpack.env.AGENT_UNPACK_LIMIT_MB, links = true) {
  const command = links ? unpack.run : unpack.run.replace(" -I ", ' -I -c "$WITHOUT_LINKS" ');
  const ran = spawnSync("bash", ["--noprofile", "--norc", "-eo", "pipefail", "-c", command], { cwd: temp, encoding: "utf8", timeout: STUCK, killSignal: "SIGKILL", env: { ...process.env, RUNNER_TEMP: dir, RUNNER_OS: windows ? "Windows" : "Linux", AGENT_UNPACK_LIMIT_MB: limit, WITHOUT_LINKS } });
  return { status: ran.status, said: ran.stdout + ran.stderr };
}
function pack(dir, name, files) {
  const made = join(dir, "made");
  for (const [path, text] of Object.entries(files)) write(join(made, path), text, path.endsWith(".sh") ? 0o755 : 0o644);
  mkdirSync(downloaded(dir, name), { recursive: true });
  execFileSync("tar", ["-czf", "../packed.tgz", "."], { cwd: made });
  renameSync(join(dir, "packed.tgz"), join(downloaded(dir, name), "artifact.tgz"));
}
function craft(dir, name, members) {
  mkdirSync(downloaded(dir, name), { recursive: true });
  const python = `import io, json, sys, tarfile
with tarfile.open(sys.argv[1], "w:gz") as made:
    for name, kind, value, *pax in json.load(sys.stdin):
        size = pax[0].pop("negative", None) if pax else None
        member = tarfile.TarInfo(name)
        member.pax_headers = pax[0] if pax else {}
        member.type = getattr(tarfile, kind)
        text = value.encode() if kind == "REGTYPE" else b""
        member.linkname = "" if kind == "REGTYPE" else value
        member.size = len(text)
        if size:
            member.size = size
            made.fileobj.write(member.tobuf(tarfile.GNU_FORMAT))
            made.offset += tarfile.BLOCKSIZE
        else:
            made.addfile(member, io.BytesIO(text))`;
  execFileSync(windows ? "python" : "python3", ["-I", "-c", python, join(downloaded(dir, name), "artifact.tgz")], { input: JSON.stringify(members) });
}

test("the unpack step runs the workflow's own script before the command, only when something was downloaded", () => {
  assert.ok(unpack, "agent-check.yml unpacks what other agent checks packed");
  assert.equal(unpack.if, "inputs.downloads != ''");
  assert.match(unpack.run, / -I \.agent-check-tools\/scripts\/ci\/unpack-agent-artifacts\.py "\$RUNNER_TEMP\/agent-downloads"$/m);
  const python = steps.findIndex((step) => step.uses?.startsWith("actions/setup-python@"));
  for (const earlier of [at("Download artifacts of other runs"), at("The workflow's own CI scripts, from main"), python]) assert.ok(earlier >= 0 && earlier < steps.indexOf(unpack));
  assert.ok(steps.indexOf(unpack) < at("Run"));
});

test("an agent check's files are there directly, and its archive stays for commands that unpack it", real, (t) => {
  const dir = runner(t);
  pack(dir, "11/agent-check-a", { "before.so.zst": "app", "deep/run.sh": "go" });
  const { status, said } = run(dir);
  assert.equal(status, 0, said);
  const folder = downloaded(dir, "11/agent-check-a");
  assert.deepEqual(readdirSync(folder).toSorted(), ["artifact.tgz", "before.so.zst", "deep"]);
  assert.equal(readFileSync(join(folder, "before.so.zst"), "utf8"), "app");
  if (!windows) assert.equal(lstatSync(join(folder, "deep/run.sh")).mode & 0o777, 0o755);
  assert.deepEqual(readdirSync(dirname(folder)), ["agent-check-a"], "nothing is left beside it");
  mkdirSync(join(folder, "by-hand"));
  execFileSync("tar", ["-xzf", "artifact.tgz", "-C", "by-hand"], { cwd: folder });
  assert.equal(readFileSync(join(folder, "by-hand/before.so.zst"), "utf8"), "app");
});

test("files that are already unpacked, and artifacts of other workflows, stay as they are", real, (t) => {
  const dir = runner(t);
  pack(dir, "12/agent-check-b", { "a.txt": "packed" });
  write(join(downloaded(dir, "12/agent-check-b"), "a.txt"), "already here");
  write(join(downloaded(dir, "13/agent-check-c"), "b.txt"), "no archive");
  pack(dir, "14/linux-bins", { "a.txt": "packed" });
  const { status, said } = run(dir);
  assert.equal(status, 0, said);
  assert.equal(readFileSync(join(downloaded(dir, "12/agent-check-b"), "a.txt"), "utf8"), "already here");
  assert.deepEqual(readdirSync(downloaded(dir, "13/agent-check-c")), ["b.txt"]);
  assert.deepEqual(readdirSync(downloaded(dir, "14/linux-bins")), ["artifact.tgz"]);
  assert.equal(run(runner(t)).status, 0, "a kept app that is gone leaves nothing to unpack");
});

test("the metadata a Mac's tar packs beside each file isn't left as a file, and a real ._ file is", real, (t) => {
  const dir = runner(t);
  const metadata = "\u0000\u0005\u0016\u0007more";
  craft(dir, "19/agent-check-mac", [["._.", "REGTYPE", metadata], ["deep/._a.txt", "REGTYPE", metadata], ["deep/a.txt", "REGTYPE", "a"], ["deep/._mine", "REGTYPE", "mine"]]);
  const { status, said } = run(dir);
  assert.equal(status, 0, said);
  const folder = downloaded(dir, "19/agent-check-mac");
  assert.deepEqual(readdirSync(folder).toSorted(), ["artifact.tgz", "deep"]);
  assert.deepEqual(readdirSync(join(folder, "deep")).toSorted(), ["._mine", "a.txt"]);
});

test("links inside an artifact work, as in a macOS app", { skip: real.skip || (windows && "links need a privilege") }, (t) => {
  const dir = runner(t);
  craft(dir, "15/agent-check-d", [["app/A/core", "REGTYPE", "core"], ["app/Current", "SYMTYPE", "A"], ["app/same", "LNKTYPE", "app/A/core"]]);
  const { status, said } = run(dir);
  assert.equal(status, 0, said);
  const app = join(downloaded(dir, "15/agent-check-d"), "app");
  assert.equal(readlinkSync(join(app, "Current")), "A");
  assert.equal(readFileSync(join(app, "Current/core"), "utf8") + readFileSync(join(app, "same"), "utf8"), "corecore");
});

test("an archive that reaches outside its folder fails the step, writes nothing, and the others still unpack", real, (t) => {
  const dir = runner(t);
  const outside = join(dir, "outside");
  mkdirSync(outside);
  const unsafe = {
    absolute: [[join(outside, "new").replaceAll("\\", "/"), "REGTYPE", "x"]],
    "absolute-inside": [["/new", "REGTYPE", "x"]],
    parent: [["../../../outside/new", "REGTYPE", "x"]],
    "parent-later": [["fine/../../../../outside/new", "REGTYPE", "x"]],
    "link-absolute": [["way", "SYMTYPE", outside], ["way/new", "REGTYPE", "x"]],
    "link-parent": [["way", "SYMTYPE", "../../../outside"], ["way/new", "REGTYPE", "x"]],
    "hard-link": [["way", "LNKTYPE", "../../../outside/secret"]],
    pipe: [["pipe", "FIFOTYPE", ""]],
  };
  write(join(outside, "secret"), "secret");
  for (const [name, members] of Object.entries(unsafe)) craft(dir, `16/agent-check-${name}`, [["good.txt", "REGTYPE", "good"], ...members]);
  craft(dir, "17/agent-check-good", [["good.txt", "REGTYPE", "good"]]);
  const { status, said } = run(dir);
  assert.equal(status, 1, said);
  assert.doesNotMatch(said, /Traceback/);
  for (const name of Object.keys(unsafe)) {
    assert.ok(said.includes(`::error::couldn't unpack 16/agent-check-${name}: `), `${name}: ${said}`);
    assert.deepEqual(readdirSync(downloaded(dir, `16/agent-check-${name}`)), ["artifact.tgz"], name);
  }
  assert.deepEqual(readdirSync(outside), ["secret"]);
  assert.deepEqual(readdirSync(downloaded(dir, "16")).filter((name) => name.startsWith(".")), []);
  assert.ok(existsSync(join(downloaded(dir, "17/agent-check-good"), "good.txt")));
});

test("an artifact that holds its own artifact.tgz stays packed, so neither is lost", real, (t) => {
  const dir = runner(t);
  const packed = (name) => join(downloaded(dir, name), "artifact.tgz");
  craft(dir, "20/agent-check-own", [["artifact.tgz", "REGTYPE", "the payload's own"], ["a.txt", "REGTYPE", "a"]]);
  if (!windows) craft(dir, "20/agent-check-own-link", [["artifact.tgz", "SYMTYPE", "gone"]]);
  craft(dir, "21/agent-check-deeper", [["deep/artifact.tgz", "REGTYPE", "inner"]]);
  const sent = readFileSync(packed("20/agent-check-own"));
  const { status, said } = run(dir);
  assert.equal(status, 0, said);
  for (const name of windows ? ["agent-check-own"] : ["agent-check-own", "agent-check-own-link"]) {
    assert.ok(said.includes(`::warning::20/${name} holds its own artifact.tgz, so it stays packed`), said);
    assert.deepEqual(readdirSync(downloaded(dir, `20/${name}`)), ["artifact.tgz"]);
  }
  assert.deepEqual(readFileSync(packed("20/agent-check-own")), sent, "the archive that was sent");
  assert.deepEqual(readdirSync(downloaded(dir, "20")).filter((name) => name.startsWith(".")), []);
  assert.equal(readFileSync(join(downloaded(dir, "21/agent-check-deeper"), "deep/artifact.tgz"), "utf8"), "inner");
});

test("artifacts that unpack to more than the limit fail the step before they fill the disk", real, (t) => {
  assert.ok(Number(unpack.env.AGENT_UNPACK_LIMIT_MB) > 1024, "more than an artifact may be packed");
  const dir = runner(t);
  const megabytes = (count) => "0".repeat(count << 20);
  craft(dir, "22/agent-check-1", [["a", "REGTYPE", megabytes(1)], ["b", "REGTYPE", megabytes(2)]]);
  craft(dir, "22/agent-check-2", [["claims", "REGTYPE", "x", { "GNU.sparse.map": "0,1", "GNU.sparse.size": String(2 ** 40) }]]);
  craft(dir, "22/agent-check-3", [["a", "REGTYPE", megabytes(1)]]);
  craft(dir, "22/agent-check-4", [["a", "REGTYPE", megabytes(1)]]);
  craft(dir, "22/agent-check-5", [["a", "REGTYPE", "over"]]);
  const { status, said } = run(dir, "2");
  assert.equal(status, 1, said);
  for (const name of ["1", "2", "5"]) {
    assert.ok(said.includes(`::error::couldn't unpack 22/agent-check-${name}: the artifacts of one run unpack to more than 2 MB`), said);
    assert.deepEqual(readdirSync(downloaded(dir, `22/agent-check-${name}`)), ["artifact.tgz"]);
  }
  for (const name of ["3", "4"]) assert.deepEqual(readdirSync(downloaded(dir, `22/agent-check-${name}`)).toSorted(), ["a", "artifact.tgz"], "a refused one takes no room");
});

test("a negative size can't make room for more than the limit", real, (t) => {
  const dir = runner(t);
  const three = ["big", "REGTYPE", "0".repeat(3 << 20)];
  craft(dir, "23/agent-check-dir", [["folder", "DIRTYPE", "", { negative: -(4 << 20) }], three]);
  craft(dir, "23/agent-check-file", [["file", "REGTYPE", "", { negative: -(4 << 20) }], three]);
  const { status, said } = run(dir, "2");
  assert.equal(status, 1, said);
  assert.doesNotMatch(said, /Traceback/);
  assert.match(said, /::error::couldn't unpack 23\/agent-check-dir: 'folder' has a negative size/);
  assert.match(said, /::error::couldn't unpack 23\/agent-check-file: ('file' has a negative size|invalid offset)/, "newer Pythons refuse it themselves");
  for (const name of ["dir", "file"]) assert.deepEqual(readdirSync(downloaded(dir, `23/agent-check-${name}`)), ["artifact.tgz"]);
});

test("where links can't be made, a copy is counted once", real, (t) => {
  const dir = runner(t);
  const file = ["a", "REGTYPE", "0".repeat(1 << 20)];
  craft(dir, "24/agent-check-fits", [file, ["b", "SYMTYPE", "a"]]);
  const fits = run(dir, "2", false);
  assert.equal(fits.status, 0, fits.said);
  assert.equal(readFileSync(join(downloaded(dir, "24/agent-check-fits"), "b")).length, 1 << 20);
  rmSync(downloaded(dir, "24"), { recursive: true });
  craft(dir, "24/agent-check-over", [file, ["b", "SYMTYPE", "a"], ["c", "SYMTYPE", "a"]]);
  const over = run(dir, "2", false);
  assert.equal(over.status, 1, over.said);
  assert.match(over.said, /unpack to more than 2 MB/);
});

test("a hard link to a link is refused, since the copy would point somewhere else", { skip: real.skip || (windows && "links need a privilege") }, (t) => {
  const dir = runner(t);
  craft(dir, "25/agent-check-moved", [["target", "REGTYPE", "x"], ["deep/link", "SYMTYPE", "../target"], ["link", "LNKTYPE", "deep/link"]]);
  const { status, said } = run(dir);
  assert.equal(status, 1, said);
  assert.match(said, /::error::couldn't unpack 25\/agent-check-moved: 'link' is a hard link to a symbolic link/);
  assert.deepEqual(readdirSync(downloaded(dir, "25/agent-check-moved")), ["artifact.tgz"]);
});

test("a cut-off archive fails the step and says which one", real, (t) => {
  const dir = runner(t);
  pack(dir, "18/agent-check-cut", { "a.txt": "a".repeat(5000) });
  const packed = join(downloaded(dir, "18/agent-check-cut"), "artifact.tgz");
  writeFileSync(packed, readFileSync(packed).subarray(0, 60));
  const { status, said } = run(dir);
  assert.equal(status, 1, said);
  assert.match(said, /::error::couldn't unpack 18\/agent-check-cut: /);
  assert.doesNotMatch(said, /Traceback/);
  assert.deepEqual(readdirSync(dirname(packed)), ["artifact.tgz"]);
});
