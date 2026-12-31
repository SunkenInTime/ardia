import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { afterEach, beforeEach, mock, spyOn, test } from "bun:test";
import * as commits from "../src/skill-commit.ts";
import { install, installDetected, MARKER_MAX_BYTES, refresh } from "../src/skills.ts";
import * as skillFiles from "../src/skill-files.ts";
import "./libc-loaded.ts";

const { SKILL_FILES } = skillFiles;

let home = "";
let saved: string | undefined;

beforeEach(() => {
  home = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "ardia-skills-")));
  saved = process.env.HOME;
  process.env.HOME = home;
  process.env.ARDIA_CLI_HOME = path.join(home, "cli");
});

afterEach(() => {
  process.env.HOME = saved;
  delete process.env.ARDIA_CLI_HOME;
  fs.rmSync(home, { recursive: true, force: true });
});

const folder = () => path.join(home, ".agents", "skills", "ardia");

function tree(root: string): string[] {
  const out: string[] = [];
  const walk = (dir: string, prefix: string) => {
    for (const name of fs.readdirSync(dir).sort()) {
      const full = path.join(dir, name);
      const info = fs.lstatSync(full);
      if (info.isDirectory()) walk(full, `${prefix}${name}/`);
      else out.push(`${prefix}${name}:${info.isSymbolicLink() ? "link" : fs.readFileSync(full, "utf8")}`);
    }
  };
  walk(root, "");
  return out;
}

test("a failed update leaves the old install exactly as it was", async () => {
  fs.mkdirSync(path.join(folder(), "references"), { recursive: true });
  fs.writeFileSync(path.join(folder(), ".ardia-skill"), JSON.stringify({ vendor: "ardia", files: ["SKILL.md", "references/old.md"] }));
  fs.writeFileSync(path.join(folder(), "SKILL.md"), "old skill\n");
  fs.writeFileSync(path.join(folder(), "references", "old.md"), "old ref\n");
  fs.mkdirSync(path.join(folder(), "references", "config.md"));
  const before = tree(folder());
  const done = await install(["general"], false, false);
  assert.equal(done.status, 1);
  assert.match(done.out[0] ?? "", /references[\\/]config\.md is a folder; move it away first$/);
  assert.deepEqual(tree(folder()), before);
  assert.deepEqual(fs.readdirSync(path.dirname(folder())).sort(), ["ardia"]);
});

test("an old project copy that was cut off is finished by a refresh in that project", async () => {
  const old = { "SKILL.md": "old skill\n", "references/old.md": "old ref\n" };
  const hashes = Object.entries(old).map(([name, text]) => [name, createHash("sha256").update(text).digest("hex")]);
  const real = { ...skillFiles };
  mock.module("../src/skill-files.ts", () => ({ ...real, SKILL_HASHES: JSON.stringify({ versions: [Object.fromEntries(hashes)] }) }));
  const project = path.join(home, "project", ".agents", "skills", "ardia");
  const read = (name: string) => fs.readFileSync(path.join(project, name), "utf8");
  fs.mkdirSync(path.join(project, "references"), { recursive: true });
  for (const [name, text] of Object.entries(old)) fs.writeFileSync(path.join(project, name), text);
  const cut = spyOn(commits, "commitPack").mockImplementation((...given: Parameters<typeof commits.commitPack>) => {
    fs.writeFileSync(path.join(project, ".ardia-skill"), given[6]);
    fs.rmSync(path.join(project, "SKILL.md"));
    throw new commits.SkillError("cut off");
  });
  const from = process.cwd();
  process.chdir(path.join(home, "project"));
  try {
    assert.equal((await install(["general"], true, false)).status, 1);
    cut.mockRestore();
    mock.module("../src/skill-files.ts", () => real);
    const claim = JSON.parse(read(".ardia-skill")) as { files: string[]; hash?: string };
    assert.deepEqual(claim.files, [...new Set(["references/old.md", ...SKILL_FILES.map(([name]) => name)])].sort());
    assert.equal(claim.hash, undefined);
    const marker = path.join(project, ".ardia-skill");
    const kept = read(".ardia-skill");
    fs.appendFileSync(marker, " ".repeat(MARKER_MAX_BYTES));
    const unread = { status: 1, out: [`error ${project}: can't read .ardia-skill; run \`ardia skills refresh\` again`] };
    assert.deepEqual(await refresh(), unread);
    fs.writeFileSync(marker, kept);
    assert.deepEqual(await refresh(), { status: 0, out: [`refreshed ${project}`] });
    assert.equal(read("SKILL.md"), SKILL_FILES[0]?.[1]);
    fs.appendFileSync(marker, " ".repeat(MARKER_MAX_BYTES));
    process.chdir(home);
    assert.deepEqual(await refresh(), unread);
    fs.writeFileSync(marker, kept);
    assert.deepEqual(await refresh(), { status: 0, out: [`refreshed ${project}`] });
    process.chdir(path.join(home, "project"));
    assert.equal(fs.existsSync(path.join(project, "references", "old.md")), false);
    fs.rmSync(path.join(home, "cli", "skills.json"));
    fs.writeFileSync(path.join(project, "SKILL.md"), "ours\n");
    assert.deepEqual(await refresh(), { status: 0, out: [] });
    assert.equal(read("SKILL.md"), "ours\n");
    const finished = read(".ardia-skill");
    fs.writeFileSync(marker, kept);
    const resumed = refresh();
    fs.writeFileSync(marker, finished);
    assert.deepEqual(await resumed, { status: 0, out: [] });
    assert.equal(read("SKILL.md"), "ours\n");
    assert.equal(JSON.parse(fs.readFileSync(path.join(home, "cli", "skills.json"), "utf8")).folders.some((folder: string) => folder.startsWith(project)), false);
    await install(["general"], false, false);
    fs.appendFileSync(marker, " ".repeat(MARKER_MAX_BYTES));
    const running = refresh();
    fs.writeFileSync(marker, finished);
    assert.deepEqual(await running, { status: 0, out: [`refreshed ${folder()}`] });
    assert.equal(read("SKILL.md"), "ours\n");
  } finally {
    process.chdir(from);
    cut.mockRestore();
    mock.module("../src/skill-files.ts", () => real);
  }
});

test("a folder list too long to read back is never saved over the last good one", async () => {
  const list = path.join(home, "cli", "skills.json");
  const text = JSON.stringify({ folders: [path.join(home, "x".repeat(MARKER_MAX_BYTES - 2 * home.length - 50))] });
  fs.mkdirSync(path.dirname(list), { recursive: true });
  fs.writeFileSync(list, text);
  assert.ok(text.length < MARKER_MAX_BYTES);
  assert.equal((await install(["general"], false, false)).status, 0);
  assert.equal(fs.readFileSync(list, "utf8"), text);
});

test("a symlinked ancestor of the destination is never followed", async () => {
  const elsewhere = path.join(home, "elsewhere");
  fs.mkdirSync(elsewhere);
  fs.mkdirSync(path.join(home, ".agents"));
  fs.symlinkSync(elsewhere, path.join(home, ".agents", "skills"), process.platform === "win32" ? "junction" : "dir");
  const done = await install(["general"], false, false);
  assert.equal(done.status, 1);
  assert.match(done.out[0] ?? "", /\.agents[\\/]skills isn't a plain folder; move it away first$/);
  assert.deepEqual(fs.readdirSync(elsewhere), []);
  fs.writeFileSync(path.join(elsewhere, "keep.txt"), "x");
  fs.mkdirSync(path.join(elsewhere, "ardia"));
  fs.writeFileSync(path.join(elsewhere, "ardia", ".ardia-skill"), JSON.stringify({ vendor: "ardia", files: ["SKILL.md"] }));
  const refreshed = await refresh();
  assert.deepEqual(refreshed.out, [`skipped ${folder()}: not installed by ardia skills install (no .ardia-skill marker)`]);
  assert.deepEqual(fs.readdirSync(path.join(elsewhere, "ardia")), [".ardia-skill"]);
});

test("--replace overwrites only the shipped files and keeps the rest of a foreign folder", async () => {
  fs.mkdirSync(folder(), { recursive: true });
  fs.writeFileSync(path.join(folder(), "SKILL.md"), "theirs\n");
  fs.writeFileSync(path.join(folder(), "notes.txt"), "keep me\n");
  const done = await install(["general"], false, false, true);
  assert.equal(done.status, 0, done.out.join("\n"));
  assert.equal(fs.readFileSync(path.join(folder(), "notes.txt"), "utf8"), "keep me\n");
  assert.equal(fs.readFileSync(path.join(folder(), "SKILL.md"), "utf8"), SKILL_FILES[0]?.[1]);
  const marker = JSON.parse(fs.readFileSync(path.join(folder(), ".ardia-skill"), "utf8"));
  assert.deepEqual(marker.files, SKILL_FILES.map(([name]) => name));
});

test("--replace removes a linked folder, never its target", async () => {
  const target = path.join(home, "target");
  fs.mkdirSync(target);
  fs.writeFileSync(path.join(target, "SKILL.md"), "theirs\n");
  fs.mkdirSync(path.dirname(folder()), { recursive: true });
  fs.symlinkSync(target, folder(), process.platform === "win32" ? "junction" : "dir");
  const done = await install(["general"], false, false, true);
  assert.equal(done.status, 0, done.out.join("\n"));
  assert.equal(fs.lstatSync(folder()).isDirectory(), true);
  assert.deepEqual(fs.readdirSync(target), ["SKILL.md"]);
  assert.equal(fs.readFileSync(path.join(target, "SKILL.md"), "utf8"), "theirs\n");
});

test("automatic setup discovers agents together and respects removed and custom skills", async () => {
  for (const dir of [".codex", ".claude", ".cursor/skills/ardia", ".config/opencode"]) {
    fs.mkdirSync(path.join(home, dir), { recursive: true });
  }
  const custom = path.join(home, ".cursor/skills/ardia/SKILL.md");
  fs.writeFileSync(custom, "mine");
  const first = await installDetected(false);
  assert.equal(first.status, 0);
  assert.deepEqual(first.counts, [["skills_installed", 3], ["skills_skipped", 1]]);
  for (const dir of [".agents", ".claude", ".config/opencode"]) {
    const skill = fs.readFileSync(path.join(home, dir, "skills/ardia/SKILL.md"), "utf8");
    assert.match(skill, /ardia browse script --close/);
  }
  fs.rmSync(folder(), { recursive: true });
  assert.equal((await installDetected(false)).status, 0);
  assert.equal((await refresh()).status, 0);
  assert.equal(fs.existsSync(folder()), false);
  assert.equal(fs.readFileSync(custom, "utf8"), "mine");
});
