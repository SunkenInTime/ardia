import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { isOutdatedByTabProcesses, isStillAhead } from "./tabProcesses.ts";

const read = (path: string) => readFileSync(new URL(path, import.meta.url), "utf8");
const rows = (JSON.parse(read("./bench.json")) as { rows: { id: string; browsers: { ardia: { version?: string } } }[] }).rows;
const COUNTED = ["memory-1", "memory-10", "memory-20", "memory-closed", "idle-cpu-20", "idle-cpu-20-steady", "idle-wakeups-20", "idle-wakeups-20-steady"];

test("memory and 20-tab CPU figures measured before 0.2.53 are outdated, nightlies of it included", () => {
  for (const id of COUNTED) {
    for (const version of ["0.2.38-nightly.8", "0.2.52", "0.2.53-nightly.10", "", null, undefined]) assert.equal(isOutdatedByTabProcesses(id, version), true, `${id} at ${version}`);
    for (const version of ["0.2.53", "0.2.54-nightly.1", "0.3.0"]) assert.equal(isOutdatedByTabProcesses(id, version), false, `${id} at ${version}`);
  }
});

test("the rows the change covers are exactly the ones in bench.json", () => {
  assert.deepEqual(rows.map(({ id }) => id).filter((id) => isOutdatedByTabProcesses(id, "0.2.52")).sort(), [...COUNTED].sort());
});

test("every other figure stays, whatever version it was measured with", () => {
  for (const { id } of rows.filter(({ id }) => !COUNTED.includes(id))) assert.equal(isOutdatedByTabProcesses(id, "0.2.38-nightly.8"), false, id);
});

test("a card shows only while Ardia is ahead of every browser on it", () => {
  assert.equal(isStillAhead([1.5, 2.6]), true);
  assert.equal(isStillAhead([0.9, 2.6]), false);
  assert.equal(isStillAhead([1, 2.6]), false);
  assert.equal(isStillAhead([]), false);
});

test("every page takes these figures through the rule, never from bench.json itself", () => {
  assert.match(read("./benchCompare.ts"), /isOutdatedByTabProcesses\(row\.id, a\.version \?\? ardiaMeta\.version\)/);
  assert.match(read("./speed.ts"), /isOutdatedByTabProcesses\(row, /);
  const card = read("../components/speed/Speed.astro");
  assert.match(card, /memory\.holds && \(\s*<article class="memory">/);
  assert.match(card, /cpu\.holds && \(\s*<article class="cpu">/);
  for (const page of ["../pages/vs/dia.astro", "../pages/vs/helium.astro", "../pages/arc.astro", "../pages/llms.txt.ts", "../pages/llms-full.txt.ts"]) {
    const text = read(page);
    assert.doesNotMatch(text, /from "[^"]*bench\.json"|less memory|\d+ MB"/, page);
  }
});
