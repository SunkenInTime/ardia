import { expect, test } from "bun:test";
import { readdirSync, readFileSync, statSync } from "node:fs";
import path from "node:path";
import { commandHelp } from "../src/browse/help.ts";
import { FIND_ACTIONS } from "../src/browse/commands/find.ts";
import { SKILL_FILES } from "../src/skill-files.ts";

const SKILL_DIR = path.resolve(import.meta.dir, "..", "assets", "skill");
const ACTION_WORDS = FIND_ACTIONS.join("|");
const BARE_FIND_ROLE = new RegExp(
  `\\bfind\\s+role\\s+(?!(?:${ACTION_WORDS})\\b)\\S+\\s+--name\\s+(?:"[^"]+"|'[^']+'|\\S+)(?![^\\n\`.;)]*\\b(?:${ACTION_WORDS})\\b)`,
  "u",
);

function walk(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const full = path.join(dir, name);
    return statSync(full).isDirectory() ? walk(full) : [path.relative(SKILL_DIR, full).split(path.sep).join("/")];
  });
}

test("every file under assets/skill is embedded, with the same text, and nothing else is", () => {
  const onDisk = walk(SKILL_DIR).sort();
  expect(SKILL_FILES.map(([name]) => name).sort()).toEqual(onDisk);
  for (const [name, text] of SKILL_FILES) expect(text, name).toBe(readFileSync(path.join(SKILL_DIR, name), "utf8"));
});

test("SKILL.md, embedded skill assets, and find help warn that bare find clicks by default and never present bare find as read-only", () => {
  const embedded = new Map(SKILL_FILES);
  const skill = embedded.get("SKILL.md") ?? "";
  const commands = embedded.get("references/commands.md") ?? "";
  const troubleshooting = embedded.get("references/troubleshooting.md") ?? "";
  const findHelp = commandHelp("find");
  const allHelp = commandHelp("--all");

  expect(skill).toBe(readFileSync(path.join(SKILL_DIR, "SKILL.md"), "utf8"));
  expect(skill.split("\n").length).toBeLessThanOrEqual(80);
  expect(skill).toMatch(/`find` clicks by default/u);
  expect(skill).toMatch(/triggers `click`/u);
  expect(skill).toContain("ardia browse snapshot -i");
  expect(skill).toContain("ardia browse find role button --name Save text");
  expect(skill).toContain("ardia browse find role button --name Save is visible");

  expect("Find a control with find role button --name Save.").toMatch(BARE_FIND_ROLE);
  expect("`find role button --name Save`").toMatch(BARE_FIND_ROLE);
  expect("`find role button --name Save text`").not.toMatch(BARE_FIND_ROLE);
  expect("`find role button --name Save is visible`").not.toMatch(BARE_FIND_ROLE);
  expect("`find role button --name Save click`").not.toMatch(BARE_FIND_ROLE);

  for (const [name, text] of SKILL_FILES) {
    expect(text, `${name} must not show bare find role ... --name ... without an explicit action`).not.toMatch(BARE_FIND_ROLE);
  }
  expect(findHelp).not.toMatch(BARE_FIND_ROLE);
  expect(allHelp).not.toMatch(BARE_FIND_ROLE);

  expect(commands).toContain("action defaults to click (triggers side effects); pass text, hover, or is <state> to inspect without clicking");
  expect(troubleshooting).toContain("Bare `find` (no action) defaults to `click`");
  expect(findHelp).toContain("Bare `find` (with no action) clicks the matched element and triggers side effects.");
  expect(findHelp).toContain("find role button --name Save text");
  expect(findHelp).toContain("find role button --name Save is visible");
  expect(allHelp).toContain("omitting [action] clicks the match (triggers side effects)");
});
