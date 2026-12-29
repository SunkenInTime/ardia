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
const limits = unpack.env;
const breaking = (python) => `import os, pathlib, runpy, shutil, sys
${python}
sys.argv = sys.argv[1:]
runpy.run_path(sys.argv[0], run_name="__main__")`;
const WITHOUT_LINKS = breaking(`def refuse(*_, **__): raise OSError("no privilege to make links")
os.symlink = refuse`);
const SECOND_MOVE_FAILS = `moves, move = [], pathlib.Path.rename
def rename(path, target):
    moves.append(target)
    if len(moves) == 2: raise OSError("the disk said no")
    return move(path, target)
pathlib.Path.rename = rename`;
const REMOVING_FAILS = `def rmtree(*_, **__): raise OSError("a file is in use")
shutil.rmtree = rmtree`;
const partialCleanup = (removed) => breaking(`${SECOND_MOVE_FAILS}
remove_tree = shutil.rmtree
def rmtree(path):
    if path.name != ".agent-check-1":
        return remove_tree(path)
    (path / "${removed}").unlink()
    raise OSError("cleanup interrupted")
shutil.rmtree = rmtree`);
function run(dir, { megabytes = limits.AGENT_UNPACK_LIMIT_MB, files = limits.AGENT_UNPACK_LIMIT_FILES, broken = "" } = {}) {
  const command = broken ? unpack.run.replace(" -I ", ' -I -c "$BROKEN" ') : unpack.run;
  const ran = spawnSync("bash", ["--noprofile", "--norc", "-eo", "pipefail", "-c", command], {
    cwd: temp,
    encoding: "utf8",
    timeout: STUCK,
    killSignal: "SIGKILL",
    env: { ...process.env, RUNNER_TEMP: dir, RUNNER_OS: windows ? "Windows" : "Linux", AGENT_UNPACK_LIMIT_MB: megabytes, AGENT_UNPACK_LIMIT_FILES: files, BROKEN: broken },
  });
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
    for name, kind, value, *pax in json.load(open(sys.argv[2], encoding="utf-8")):
        size = pax[0].pop("negative", None) if pax else None
        member = tarfile.TarInfo(name)
        member.pax_headers = pax[0] if pax else {}
        member.type = getattr(tarfile, kind)
        text = value.encode() if kind in ("REGTYPE", "XGLTYPE", "GNUTYPE_LONGNAME") else b""
        member.linkname = "" if text else value
        member.size = len(text)
        if size:
            member.size = size
            made.fileobj.write(member.tobuf(tarfile.GNU_FORMAT))
            made.offset += tarfile.BLOCKSIZE
        else:
            made.addfile(member, io.BytesIO(text))`;
  const list = join(dir, "members.json");
  writeFileSync(list, JSON.stringify(members));
  execFileSync(windows ? "python" : "python3", ["-I", "-c", python, join(downloaded(dir, name), "artifact.tgz"), list], { timeout: STUCK });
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
  const { status, said } = run(dir, { megabytes: "2" });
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
  const { status, said } = run(dir, { megabytes: "2" });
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
  const fits = run(dir, { megabytes: "2", files: "2", broken: WITHOUT_LINKS });
  assert.equal(fits.status, 0, fits.said);
  assert.equal(readFileSync(join(downloaded(dir, "24/agent-check-fits"), "b")).length, 1 << 20);
  rmSync(downloaded(dir, "24"), { recursive: true });
  craft(dir, "24/agent-check-over", [file, ["b", "SYMTYPE", "a"], ["c", "SYMTYPE", "a"]]);
  const over = run(dir, { megabytes: "2", broken: WITHOUT_LINKS });
  assert.equal(over.status, 1, over.said);
  assert.match(over.said, /unpack to more than 2 MB/);
});

test("two copies of a later file use exactly three entries when links can't be made", real, (t) => {
  const dir = runner(t);
  craft(dir, "40/agent-check-copies", [["b", "SYMTYPE", "a"], ["c", "SYMTYPE", "a"], ["a", "REGTYPE", "data"]]);
  const { status, said } = run(dir, { files: "3", broken: WITHOUT_LINKS });
  assert.equal(status, 0, said);
  for (const name of ["a", "b", "c"]) assert.equal(readFileSync(join(downloaded(dir, "40/agent-check-copies"), name), "utf8"), "data");
});

test("a skipped link releases its entry but keeps its implied folder charged", real, (t) => {
  const dir = runner(t);
  craft(dir, "46/agent-check-first", [["first", "REGTYPE", ""]]);
  craft(dir, "47/agent-check-fits", [["dir/a", "SYMTYPE", "missing"], ["dir/a", "REGTYPE", "data"], ["b", "REGTYPE", ""]]);
  craft(dir, "48/agent-check-over", [["extra", "REGTYPE", ""]]);
  const { status, said } = run(dir, { files: "4", broken: WITHOUT_LINKS });
  assert.equal(status, 1, said);
  assert.match(said, /47\/agent-check-fits unpacked/);
  assert.equal(readFileSync(downloaded(dir, "47/agent-check-fits/dir/a"), "utf8"), "data");
  assert.match(said, /48\/agent-check-over: the artifacts of one run hold more than 4 files and folders/);
});

test("writing through a dangling link counts the new file once, even on a repeated write", { skip: real.skip || (windows && "links need a privilege") }, (t) => {
  const dir = runner(t);
  const members = [["link", "SYMTYPE", "target"], ["link", "REGTYPE", "first"], ["extra/child", "REGTYPE", ""]];
  craft(dir, "41/agent-check-over", [...members, ["another", "REGTYPE", ""]]);
  craft(dir, "42/agent-check-fits", [...members, ["link", "REGTYPE", "last"]]);
  const { status, said } = run(dir, { files: "4" });
  assert.equal(status, 1, said);
  assert.match(said, /41\/agent-check-over: the artifacts of one run hold more than 4 files and folders/);
  assert.match(said, /42\/agent-check-fits unpacked/);
  assert.deepEqual(readdirSync(downloaded(dir, "41/agent-check-over")), ["artifact.tgz"]);
  const folder = downloaded(dir, "42/agent-check-fits");
  assert.equal(readlinkSync(join(folder, "link")), "target");
  assert.equal(readFileSync(join(folder, "target"), "utf8"), "last");
});

test("a hard link to a link is refused, since the copy would point somewhere else", { skip: real.skip || (windows && "links need a privilege") }, (t) => {
  const dir = runner(t);
  craft(dir, "25/agent-check-moved", [["target", "REGTYPE", "x"], ["deep/link", "SYMTYPE", "../target"], ["link", "LNKTYPE", "deep/link"]]);
  const { status, said } = run(dir);
  assert.equal(status, 1, said);
  assert.match(said, /::error::couldn't unpack 25\/agent-check-moved: 'link' is a hard link to a symbolic link/);
  assert.deepEqual(readdirSync(downloaded(dir, "25/agent-check-moved")), ["artifact.tgz"]);
});

test("a sparse file that holds more than its size says is refused before it is written", real, (t) => {
  const dir = runner(t);
  const sparse = (map, size) => ({ "GNU.sparse.map": map, "GNU.sparse.size": String(size) });
  const three = "x".repeat(3 << 20);
  craft(dir, "26/agent-check-more", [["file", "REGTYPE", three, sparse(`0,${3 << 20}`, 1)]]);
  craft(dir, "26/agent-check-negative", [["file", "REGTYPE", "endend", sparse("0,3,0,3,3,-3", 3)]]);
  craft(dir, "26/agent-check-far", [["file", "REGTYPE", "end", sparse(`${2 ** 40},3`, 3)]]);
  craft(dir, "26/agent-check-before", [["file", "REGTYPE", "end", sparse("-3,3", 3)]]);
  craft(dir, "26/agent-check-twice", [["file", "REGTYPE", "endend", sparse("0,3,0,3", 3)]]);
  craft(dir, "27/agent-check-real", [["file", "REGTYPE", "end", sparse("1000,3,1003,0", 1003)]]);
  const { status, said } = run(dir);
  assert.equal(status, 1, said);
  for (const name of ["more", "negative", "far", "before", "twice"]) {
    assert.ok(said.includes(`::error::couldn't unpack 26/agent-check-${name}: 'file' holds more than its size says`), said);
    assert.deepEqual(readdirSync(downloaded(dir, `26/agent-check-${name}`)), ["artifact.tgz"]);
  }
  assert.equal(readFileSync(join(downloaded(dir, "27/agent-check-real"), "file"), "utf8"), `${"\0".repeat(1000)}end`);
});

test("artifacts with more files than the limit fail the step, and a refused one takes no room", real, (t) => {
  assert.ok(Number(limits.AGENT_UNPACK_LIMIT_FILES) >= 100_000, "enough for a build folder");
  const dir = runner(t);
  const files = (count) => Array.from({ length: count }, (_, index) => [`f${index}`, "REGTYPE", ""]);
  craft(dir, "28/agent-check-1", files(4));
  craft(dir, "28/agent-check-2", files(3));
  craft(dir, "28/agent-check-3", files(1));
  const { status, said } = run(dir, { files: "3" });
  assert.equal(status, 1, said);
  for (const name of ["1", "3"]) assert.ok(said.includes(`::error::couldn't unpack 28/agent-check-${name}: the artifacts of one run hold more than 3 files and folders`), said);
  assert.deepEqual(["1", "2", "3"].map((name) => readdirSync(downloaded(dir, `28/agent-check-${name}`)).length), [1, 4, 1]);
});

test("folders that an archive only implies count too, each of them once", real, (t) => {
  const dir = runner(t);
  const empty = (...names) => names.map((name) => [name, "REGTYPE", ""]);
  craft(dir, "31/agent-check-1", empty("a/b/c/one"));
  craft(dir, "31/agent-check-2", [["./a", "DIRTYPE", ""], ...empty("./a/one", "./a/two")]);
  const { status, said } = run(dir, { files: "3" });
  assert.equal(status, 1, said);
  assert.match(said, /::error::couldn't unpack 31\/agent-check-1: the artifacts of one run hold more than 3 files and folders/);
  assert.deepEqual(readdirSync(downloaded(dir, "31/agent-check-1")), ["artifact.tgz"]);
  assert.deepEqual(readdirSync(join(downloaded(dir, "31/agent-check-2"), "a")).toSorted(), ["one", "two"]);
  const exact = runner(t);
  craft(exact, "31/agent-check-3", [[".", "DIRTYPE", ""], ["./a", "DIRTYPE", ""], ...empty("./a/b.txt")]);
  craft(exact, "31/agent-check-4", [...empty("c/d"), ["c", "DIRTYPE", ""], ...empty("c/d")]);
  const slashes = runner(t);
  craft(slashes, "31/agent-check-6", empty("foo/"));
  const one = run(slashes, { files: "1" });
  assert.equal(one.status, 0, one.said);
  craft(exact, "31/agent-check-5", empty("e\\f"));
  const kept = run(exact, { files: "5" });
  assert.equal(kept.status, windows ? 1 : 0, kept.said);
  assert.equal(kept.said.includes("::error::couldn't unpack 31/agent-check-5"), windows, "only Windows makes a folder of it");
});

test("a dot inside a path doesn't count the implied folder twice", real, (t) => {
  const dir = runner(t);
  craft(dir, "43/agent-check-dots", [["a/./b", "REGTYPE", "data"]]);
  const { status, said } = run(dir, { files: "2" });
  assert.equal(status, 0, said);
  assert.equal(readFileSync(join(downloaded(dir, "43/agent-check-dots"), "a/b"), "utf8"), "data");
});

test("when the files can't be moved into place, the archive is still where it was and the next one has its room", real, (t) => {
  const dir = runner(t);
  const two = [["a", "REGTYPE", "0".repeat(1 << 20)], ["b/c", "REGTYPE", "0".repeat(1 << 20)]];
  craft(dir, "29/agent-check-1", two);
  craft(dir, "29/agent-check-2", two);
  const sent = readFileSync(join(downloaded(dir, "29/agent-check-1"), "artifact.tgz"));
  const { status, said } = run(dir, { megabytes: "2", files: "3", broken: breaking(SECOND_MOVE_FAILS) });
  assert.equal(status, 1, said);
  assert.match(said, /::error::couldn't unpack 29\/agent-check-1: the disk said no$/m);
  assert.deepEqual(readdirSync(downloaded(dir, "29")).toSorted(), ["agent-check-1", "agent-check-2"]);
  assert.deepEqual(readdirSync(downloaded(dir, "29/agent-check-1")), ["artifact.tgz"]);
  assert.deepEqual(readFileSync(join(downloaded(dir, "29/agent-check-1"), "artifact.tgz")), sent);
  assert.deepEqual(readdirSync(downloaded(dir, "29/agent-check-2")).toSorted(), ["a", "artifact.tgz", "b"]);
});

test("files that can't be removed again are reported and still take their room", real, (t) => {
  const two = [["a", "REGTYPE", "0".repeat(1 << 20)], ["b/c", "REGTYPE", "0".repeat(1 << 20)]];
  for (const [limit, refused] of [[{ megabytes: "2" }, "unpack to more than 2 MB"], [{ files: "3" }, "hold more than 3 files and folders"]]) {
    const dir = runner(t);
    craft(dir, "30/agent-check-1", two);
    craft(dir, "30/agent-check-2", [["a", "REGTYPE", "over"]]);
    const { status, said } = run(dir, { ...limit, broken: breaking(`${SECOND_MOVE_FAILS}\n${REMOVING_FAILS}`) });
    assert.equal(status, 1, said);
    assert.match(said, /::error::couldn't unpack 30\/agent-check-1: the disk said no; some of its files couldn't be removed: a file is in use/);
    assert.ok(said.includes(`::error::couldn't unpack 30/agent-check-2: the artifacts of one run ${refused}`), said);
    assert.ok(existsSync(join(downloaded(dir, "30/agent-check-1"), "artifact.tgz")));
  }
});

for (const [limit, refused] of [[{ megabytes: "3" }, "unpack to more than 3 MB"], [{ files: "3" }, "hold more than 3 files and folders"]]) {
  test(`partial cleanup releases only the removed file when checking whether artifacts ${refused}`, real, (t) => {
    const dir = runner(t);
    const two = ["a", "b"].map((name) => [name, "REGTYPE", "0".repeat(1 << 20)]);
    craft(dir, "44/agent-check-1", two);
    craft(dir, "44/agent-check-2", two);
    craft(dir, "44/agent-check-3", [["extra", "REGTYPE", "x"]]);
    const { status, said } = run(dir, { ...limit, broken: partialCleanup("b") });
    assert.equal(status, 1, said);
    assert.match(said, /44\/agent-check-1: the disk said no; some of its files couldn't be removed: cleanup interrupted/);
    assert.deepEqual(readdirSync(downloaded(dir, "44/agent-check-1")).toSorted(), ["a", "artifact.tgz"]);
    assert.deepEqual(readdirSync(downloaded(dir, "44/agent-check-2")).toSorted(), ["a", "artifact.tgz", "b"], said);
    assert.ok(said.includes(`44/agent-check-3: the artifacts of one run ${refused}`), said);
  });
}

test("cleanup counts names in both folders but charges shared file contents once", { skip: real.skip || (windows && "links need a privilege") }, (t) => {
  const dir = runner(t);
  const file = ["a", "REGTYPE", "0".repeat(1 << 20)];
  craft(dir, "45/agent-check-1", [file, ["b/hard", "LNKTYPE", "a"], ["b/link", "SYMTYPE", "../a"], ["b/drop", "REGTYPE", "x"]]);
  craft(dir, "45/agent-check-2", [file]);
  const { status, said } = run(dir, { files: "5", megabytes: "2", broken: partialCleanup("b/drop") });
  assert.equal(status, 1, said);
  assert.match(said, /45\/agent-check-1: the disk said no; some of its files couldn't be removed: cleanup interrupted/);
  assert.deepEqual(readdirSync(downloaded(dir, "45/.agent-check-1/b")).toSorted(), ["hard", "link"]);
  assert.match(said, /45\/agent-check-2 unpacked/);
});

test("--download help gives both limits on an archive's list of files", () => {
  const help = execFileSync("bash", ["scripts/dev/agent/run", "--help"], { cwd: ROOT, encoding: "utf8" });
  const download = help.slice(help.indexOf("--download RUN_ID/NAME  "), help.indexOf("--fail-on-revert PATH  "));
  assert.match(download, /list of files.*1 KB per allowed file.*8 MB per entry/s);
});

test("names no file can have fail the step, and what was unpacked before them is removed", real, (t) => {
  const dir = runner(t);
  const first = ["first", "REGTYPE", "x"];
  craft(dir, "32/agent-check-link", [first, ["link", "SYMTYPE", "first", { linkpath: "a\0b" }]]);
  craft(dir, "32/agent-check-deep", [first, [`${"d/".repeat(20_000)}file`, "REGTYPE", "x"]]);
  craft(dir, "33/agent-check-good", [first]);
  const { status, said } = run(dir);
  assert.equal(status, 1, said);
  assert.doesNotMatch(said, /Traceback/);
  for (const name of ["link", "deep"]) {
    assert.ok(said.includes(`::error::couldn't unpack 32/agent-check-${name}: `), said);
    assert.deepEqual(readdirSync(downloaded(dir, `32/agent-check-${name}`)), ["artifact.tgz"]);
  }
  assert.deepEqual(readdirSync(downloaded(dir, "32")).toSorted(), ["agent-check-deep", "agent-check-link"]);
  assert.ok(existsSync(join(downloaded(dir, "33/agent-check-good"), "first")));
});

test("an archive whose list of files would fill the memory is refused before it is read", real, (t) => {
  const dir = runner(t);
  const first = ["first", "REGTYPE", "x"];
  craft(dir, "35/agent-check-long", [first, ["file", "REGTYPE", "", { path: "x".repeat(9 << 20) }]]);
  craft(dir, "35/agent-check-many", [first, ...["a", "b"].map((name) => [name, "REGTYPE", "", { comment: "x".repeat(60_000) }])]);
  craft(dir, "35/agent-check-negative", [["header", "XHDTYPE", "", { negative: -512 }]]);
  craft(dir, "36/agent-check-good", [first]);
  const { status, said } = run(dir, { files: "100" });
  const roomy = runner(t);
  craft(roomy, "35/agent-check-long", [first, ["file", "REGTYPE", "", { path: "x".repeat(9 << 20) }]]);
  assert.match(run(roomy).said, /its list of files is too large/, "one entry has its own limit");
  assert.equal(status, 1, said);
  for (const name of ["long", "many", "negative"]) {
    assert.ok(said.includes(`::error::couldn't unpack 35/agent-check-${name}: `), said);
    assert.deepEqual(readdirSync(downloaded(dir, `35/agent-check-${name}`)), ["artifact.tgz"]);
  }
  for (const name of ["long", "many"]) assert.ok(said.includes(`35/agent-check-${name}: its list of files is too large`), said);
  assert.ok(existsSync(join(downloaded(dir, "36/agent-check-good"), "first")));
});

test("a path no system can hold, and settings for every entry, are refused", real, (t) => {
  const dir = runner(t);
  craft(dir, "37/agent-check-deep", [[`${"d/".repeat(2048)}f`, "REGTYPE", ""]]);
  craft(dir, "37/agent-check-global", [["ignored", "XGLTYPE", "19 comment=a value\n"], ["file", "REGTYPE", "x"]]);
  const { status, said } = run(dir);
  assert.equal(status, 1, said);
  assert.match(said, /37\/agent-check-deep: a path in it is longer than 4096 characters/);
  assert.match(said, /37\/agent-check-global: it sets something for every entry/);
  for (const name of ["deep", "global"]) assert.deepEqual(readdirSync(downloaded(dir, `37/agent-check-${name}`)), ["artifact.tgz"]);
});

test("an archive that breaks Python's own reader is reported, and the next ones still unpack", real, (t) => {
  const dir = runner(t);
  const first = ["first", "REGTYPE", "x"];
  craft(dir, "38/agent-check-nested", [first, [`${"a/".repeat(1100)}f`, "REGTYPE", ""]]);
  craft(dir, "38/agent-check-names", [first, ...Array.from({ length: 1500 }, () => ["name", "GNUTYPE_LONGNAME", "long"])]);
  craft(dir, "38/agent-check-nowhere", [first, ["link", "LNKTYPE", "missing"]]);
  craft(dir, "39/agent-check-good", [first]);
  const { status, said } = run(dir);
  assert.equal(status, 1, said);
  assert.doesNotMatch(said, /Traceback/);
  for (const name of ["nested", "names", "nowhere"]) {
    assert.match(said, new RegExp(`::error::couldn't unpack 38/agent-check-${name}: \\S`));
    assert.deepEqual(readdirSync(downloaded(dir, `38/agent-check-${name}`)), ["artifact.tgz"]);
  }
  assert.deepEqual(readdirSync(downloaded(dir, "38")).length, 3);
  assert.ok(existsSync(join(downloaded(dir, "39/agent-check-good"), "first")));
});

test("an unexpected error still removes what was unpacked", real, (t) => {
  const dir = runner(t);
  craft(dir, "34/agent-check-odd", [["a", "REGTYPE", "x"], ["b", "REGTYPE", "x"]]);
  const { status, said } = run(dir, { broken: breaking(SECOND_MOVE_FAILS.replace("OSError(", "KeyboardInterrupt(")) });
  assert.notEqual(status, 0, said);
  assert.deepEqual(readdirSync(downloaded(dir, "34")), ["agent-check-odd"]);
  assert.deepEqual(readdirSync(downloaded(dir, "34/agent-check-odd")), ["artifact.tgz"]);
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
