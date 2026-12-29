import assert from "node:assert/strict";
import { test } from "node:test";
import { maskLiterals, production, read, rust } from "../lib/gpui-source.mjs";

const TALLY = /\bstatic\s+\w+\s*:\s*(?:\w+::)*(?:Mutex|RwLock)<\s*(?:\w+::)*PeriodTally</;
const SWITCH = /\bstatic\s+(\w+)\s*:\s*(?:\w+::)*(?:(?:Mutex|RwLock)<\s*bool\s*>|AtomicBool\b)/g;

const switches = (source) => TALLY.test(source) ? [...source.matchAll(SWITCH)].map((found) => found[1]) : [];

test("a tally kept per consent has no switch of its own (#18772)", () => {
  const locks = ["Mutex", "RwLock", "parking_lot::Mutex", "std::sync::RwLock"];
  const flags = ["AtomicBool", "std::sync::atomic::AtomicBool", ...locks.map((lock) => `${lock}<bool>`)];
  for (const flag of flags) {
    for (const lock of locks) for (const tally of ["PeriodTally", "ardia_telemetry::PeriodTally"]) {
      const source = `static TALLY: ${lock}<${tally}<Counts>> = EMPTY;\nstatic ALLOWED: ${flag} = OFF;`;
      assert.deepEqual(switches(source), ["ALLOWED"], source);
    }
    assert.deepEqual(switches(`static ALLOWED: ${flag} = OFF;`), [], "a switch beside no tally is fine");
  }
  const files = ["ardia-app", "ardia-telemetry", "ardia-ui", "ardia-webkit"]
    .flatMap((crate) => rust(`crates/${crate}/src`))
    .map((path) => [path, maskLiterals(production(read(path)))]);
  assert.ok(files.filter(([, source]) => TALLY.test(source)).length >= 4, "the tallies are found");
  const found = files.flatMap(([path, source]) => switches(source).map((name) => `${path}: ${name}`));
  assert.deepEqual(found, [], "one switch for the whole process lets any app stop another one's counts: the consent already decides");
});
