import assert from "node:assert/strict";
import { test } from "node:test";
import { functionBody, production, read } from "../../../scripts/lib/gpui-source.mjs";

const safety = "crates/webkit/src/page_safety.rs";
const lists = "crates/webkit/src/page_safety/saved_lists.rs";
const steps = [
  [safety, "history_snapshot", /\bsaved: std::time::SystemTime::now\(\),/],
  [lists, "queue_save", /unwritten\.keep\([^;]*\bsave\.saved,/],
  [safety, "write_history", /saved_lists::write_dated\(&partial, &data, saved\)[^]*std::fs::rename\(&partial, file\)/],
  [lists, "write_dated", /\.write_all\(data\)[^]*\.set_modified\(saved\)/],
];
const missing = (source) => steps.filter(([path, name, step]) => !step.test(functionBody(production(source(path)), name) ?? "")).map(([, name]) => name);

test("a tab history file has the time its list was saved, so clearing recent data keeps what was saved before it (#17502)", () => {
  assert.deepEqual(missing(read), []);
});

test("a tab history file dated by its write is noticed at every step (#17502)", () => {
  const faults = [
    [safety, "        saved: std::time::SystemTime::now(),\n    })\n", "    })\n"],
    [lists, "save.saved,", "SystemTime::now(),"],
    [safety, "saved_lists::write_dated(&partial, &data, saved)", "std::fs::write(&partial, data)"],
    [lists, "file.set_modified(saved)", "file.sync_all()"],
  ];
  assert.equal(faults.length, steps.length);
  faults.forEach(([path, from, to], at) => {
    assert.ok(read(path).includes(from), `${path} has ${from}`);
    assert.deepEqual(missing((asked) => (asked === path ? read(path).replace(from, to) : read(asked))), [steps[at][1]]);
  });
});

test("a tab history list that couldn't be written is tried again after a write that works and at quit (#17502)", () => {
  const code = production(read(safety));
  const serve = functionBody(code, "serve") ?? "";
  assert.match(serve, /HistoryJob::Flush\(_\)\) \{\s*self\.write_all_that_wait\(\);/);
  assert.match(serve, /HistoryOutcome::Snapshot \{ written: true, \.\. \}\);\s*self\.record\(outcome\);\s*if room && let Some\(save\) = self\.next_that_waits\(\)/);
  assert.match(functionBody(code, "saved_by") ?? "", /&& backlog\.waiting\.is_empty\(\)/, "a list that still waits isn't saved");
});
