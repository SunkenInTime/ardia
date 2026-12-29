import { expect, test } from "bun:test";
import { readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const TS = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const SRC = path.join(TS, "src");
const UTIL = path.join(SRC, "util");

function sources(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const full = path.join(dir, entry.name);
    return entry.isDirectory() ? [full, ...sources(full)] : [full];
  });
}

test("no Python-port compatibility layer under src: no pylib folder and no py-prefixed module", () => {
  const offenders = sources(SRC)
    .map((file) => path.relative(TS, file))
    .filter((file) => /(^|\/)py[^/]*$/i.test(file) || file.split("/").includes("pylib"));
  expect(offenders).toEqual([]);
});

test("no source imports a py-prefixed module", () => {
  const offenders: string[] = [];
  for (const file of sources(SRC).filter((name) => name.endsWith(".ts"))) {
    for (const match of readFileSync(file, "utf8").matchAll(/(?:from|import)\s*\(?\s*["']([^"']+)["']/g)) {
      const specifier = match[1] as string;
      if (specifier.startsWith(".") && /^py/i.test(path.basename(specifier))) offenders.push(`${path.relative(TS, file)} -> ${specifier}`);
    }
  }
  expect(offenders).toEqual([]);
});

test("every shared util module has direct unit tests", () => {
  const tested = readFileSync(path.join(TS, "tests", "util-modules.test.ts"), "utf8");
  const untested = readdirSync(UTIL)
    .filter((name) => name.endsWith(".ts") && name !== "unicode-data.ts")
    .filter((name) => !tested.includes(`"../src/util/${name}"`));
  expect(untested).toEqual([]);
});
