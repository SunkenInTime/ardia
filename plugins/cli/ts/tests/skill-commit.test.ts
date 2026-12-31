import { expect, test } from "bun:test";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import "./libc-loaded.ts";
import { commitPack, recoverAside, updateInPlace } from "../src/skill-commit.ts";

const DIRS = [".claude/skills"];
const claim = Buffer.from("claim");

function home(): string {
  const root = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "ardia-skill-commit-")));
  fs.mkdirSync(path.join(root, ".claude", "skills"), { recursive: true });
  return root;
}

test("publishing swaps the new pack into place in one step, or updates the folder itself on Windows, and leaves nothing beside it", () => {
  const root = home();
  const parent = path.join(root, ".claude", "skills");
  const folder = path.join(parent, "ardia");
  commitPack(folder, DIRS, [], [["SKILL.md", Buffer.from("one\n")]], ".ardia.json", Buffer.from("{}\n"), claim);
  fs.writeFileSync(path.join(folder, "notes.txt"), "kept\n");
  const before = fs.statSync(folder, { bigint: true }).ino;
  commitPack(folder, DIRS, ["SKILL.md"], [["SKILL.md", Buffer.from("two\n")]], ".ardia.json", Buffer.from("{}\n"), claim);
  expect(fs.readFileSync(path.join(folder, "SKILL.md"), "utf8")).toBe("two\n");
  expect(fs.statSync(folder, { bigint: true }).ino === before).toBe(process.platform === "win32");
  expect(fs.readFileSync(path.join(folder, "notes.txt"), "utf8")).toBe("kept\n");
  expect(fs.readdirSync(parent)).toEqual(["ardia"]);
  fs.rmSync(root, { recursive: true, force: true });
});

test("a run that died with the old pack set aside is restored or finished by the next one", () => {
  const root = home();
  const parent = path.join(root, ".claude", "skills");
  const folder = path.join(parent, "ardia");
  fs.mkdirSync(path.join(parent, ".ardia.old"));
  fs.writeFileSync(path.join(parent, ".ardia.old", "SKILL.md"), "old\n");
  recoverAside(parent, "ardia");
  expect(fs.readFileSync(path.join(folder, "SKILL.md"), "utf8")).toBe("old\n");
  expect(fs.readdirSync(parent)).toEqual(["ardia"]);
  fs.mkdirSync(path.join(parent, ".ardia.old"));
  fs.writeFileSync(path.join(parent, ".ardia.old", "SKILL.md"), "older\n");
  commitPack(folder, DIRS, ["SKILL.md"], [["SKILL.md", Buffer.from("new\n")]], ".ardia.json", Buffer.from("{}\n"), claim);
  expect(fs.readFileSync(path.join(folder, "SKILL.md"), "utf8")).toBe("new\n");
  expect(fs.readdirSync(parent)).toEqual(["ardia"]);
  fs.rmSync(root, { recursive: true, force: true });
});

test("an update in place replaces only ardia's files, and a cut-off one still counts as ardia's", () => {
  const root = home();
  const folder = path.join(root, ".claude", "skills", "ardia");
  const stage = path.join(root, "stage");
  const outside = path.join(root, "outside");
  const put = (base: string, files: Record<string, string>): void => {
    for (const [name, text] of Object.entries(files)) {
      fs.mkdirSync(path.dirname(path.join(base, name)), { recursive: true });
      fs.writeFileSync(path.join(base, name), text);
    }
  };
  const read = (name: string): string => fs.readFileSync(path.join(folder, name), "utf8");
  put(outside, { "old.md": "theirs" });
  put(folder, { "SKILL.md": "one", "gone.md": "one", docs: "one", "notes.txt": "mine" });
  fs.symlinkSync(outside, path.join(folder, "linked"), "junction");
  const previous = ["SKILL.md", "gone.md", "docs", "linked/old.md"];
  const names = ["SKILL.md", "docs/a.md"];

  put(stage, { "SKILL.md": "two", ".ardia.json": "two" });
  fs.mkdirSync(path.join(stage, "docs"));
  expect(() => updateInPlace(stage, folder, previous, names, ".ardia.json", claim)).toThrow();
  expect([read("SKILL.md"), read(".ardia.json"), read("notes.txt")]).toEqual(["two", "claim", "mine"]);

  put(stage, { "SKILL.md": "two", "docs/a.md": "two", ".ardia.json": "two" });
  updateInPlace(stage, folder, previous, names, ".ardia.json", claim);
  expect([read("SKILL.md"), read("docs/a.md"), read(".ardia.json"), read("notes.txt")]).toEqual(["two", "two", "two", "mine"]);
  expect(fs.existsSync(path.join(folder, "gone.md"))).toBe(false);
  expect(fs.readFileSync(path.join(outside, "old.md"), "utf8")).toBe("theirs");

  put(folder, { "taken/mine.txt": "mine" });
  put(stage, { "SKILL.md": "three", taken: "three", ".ardia.json": "three" });
  expect(() => updateInPlace(stage, folder, names, ["SKILL.md", "taken"], ".ardia.json", claim)).toThrow("taken is a folder; move it away first");
  expect(() => updateInPlace(stage, folder, names, ["SKILL.md", "un\0readable"], ".ardia.json", claim)).toThrow();
  if (process.platform !== "win32") {
    expect(() => updateInPlace(stage, folder, ["x".repeat(300)], ["SKILL.md"], ".ardia.json", claim)).toThrow("ENAMETOOLONG");
  }
  expect([read("SKILL.md"), read("docs/a.md"), read(".ardia.json")]).toEqual(["two", "two", "two"]);
  fs.rmSync(root, { recursive: true, force: true });
});
