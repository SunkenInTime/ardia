import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { cases } from "./early-exit-cases.ts";

const TS_DIR = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const EXPECTED = cases.map(([name, , expected]) => [name, expected]);

describe.skipIf(process.platform !== "darwin")("a program that finished before spawn returned", () => {
  let dir = "";
  let library = "";
  let note = "";

  beforeAll(() => {
    dir = fs.realpathSync(fs.mkdtempSync(path.join("/tmp", "ardia-early-exit-")));
    library = path.join(dir, "early-exit.dylib");
    note = path.join(dir, "ended");
    const built = spawnSync("/usr/bin/xcrun", ["clang", "-std=c11", "-Wall", "-Wextra", "-Werror", "-dynamiclib", "-o", library, path.join(TS_DIR, "tests", "early-exit.c")], { encoding: "utf8", timeout: 60_000 });
    expect(built.stderr).toBe("");
    expect(built.status).toBe(0);
  }, 70_000);
  afterAll(() => {
    if (dir !== "") fs.rmSync(dir, { recursive: true, force: true });
  });

  function bun(args: string[], extra: Record<string, string> = {}): { status: number | null; stdout: string; stderr: string; endedEarly: number } {
    fs.writeFileSync(note, "");
    const ran = spawnSync(process.execPath, args, { cwd: TS_DIR, encoding: "utf8", timeout: 60_000, env: { ...process.env, DYLD_INSERT_LIBRARIES: library, EARLY_EXIT_NOTE: note, EARLY_EXIT_FOLDER: dir, ...extra } });
    return { status: ran.status, stdout: ran.stdout, stderr: ran.stderr, endedEarly: fs.statSync(note).size };
  }

  test("still gives ardia its output and its end", () => {
    const ran = bun(["./tests/early-exit-program.ts"]);
    expect(ran.stderr).toBe("");
    expect(JSON.parse(ran.stdout)).toEqual(EXPECTED);
    expect(ran.endedEarly).toBe(EXPECTED.length);
  }, 70_000);

  for (const hook of [false, true]) {
    test(`is heard by a test file whose first program starts in ${hook ? "beforeAll" : "a test"}`, () => {
      const ran = bun(["test", "./tests/early-exit-probe.ts"], { EARLY_EXIT_HOOK: hook ? "1" : "0" });
      const tests = EXPECTED.length + (hook ? 2 : 1);
      expect(ran.stderr).toContain(` ${tests} pass`);
      expect(ran.stderr).toContain(" 0 fail");
      expect(ran.status).toBe(0);
      expect(ran.endedEarly).toBe(tests);
    }, 70_000);
  }
});
