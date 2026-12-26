import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { contentMarks, keepMissingMark, waitForContentMarks } from "./content-marks.mjs";

const marks = [{ premain: 30 }, { content: 90, window: 4 }, { content: 110, window: 5 }, { committed: 112, window: 4 }, { committed: 115, window: 5 }];

test("a commit counts only for the window whose content it carries, after the launch", () => {
  assert.equal(contentMarks(marks, 100).committed.committed, 115);
  assert.equal(contentMarks(marks, 80, 5).committed.committed, 115);
  assert.equal(contentMarks(marks, 80).committed.committed, 112);
  assert.equal(contentMarks(marks, 100, 4).committed, undefined);
  assert.equal(contentMarks([], 100).committed, undefined);
});

test("a late mark is waited for", async () => {
  let reads = 0;
  const found = await waitForContentMarks(() => (++reads < 3 ? [] : marks), 100);
  assert.equal(found.committed.committed, 115);
  assert.equal(reads, 3);
  assert.equal((await waitForContentMarks(() => [], 100, undefined, 0)).committed, undefined);
});

test("a launch without a mark keeps its log, marks, window state and picture, replacing an earlier run's", async (t) => {
  const out = mkdtempSync(join(tmpdir(), "content-marks-"));
  t.after(() => rmSync(out, { recursive: true, force: true }));
  const dir = join(out, "missing/launch-1"), log = join(out, "launch-1.log"), file = join(out, "bench-marks.jsonl");
  mkdirSync(dir, { recursive: true });
  writeFileSync(join(dir, "stale.txt"), "old");
  writeFileSync(log, "started\n");
  writeFileSync(file, "{}\n");
  const said = await keepMissingMark({ dir, marks: file, appLog: log, windows: async () => ({ windows: [{ frame_count: 203 }] }), picture: (to) => (writeFileSync(to, "png"), true) });
  assert.equal(said, `frames its windows drew: 203; marks.jsonl, app.log, windows.json, window.png in ${dir}`);
  assert.deepEqual(readdirSync(dir).sort(), ["app.log", "marks.jsonl", "window.png", "windows.json"]);
  assert.equal(readFileSync(join(dir, "app.log"), "utf8"), "started\n");
});

test("what can't be kept is left out and never ends the bench", async (t) => {
  const out = mkdtempSync(join(tmpdir(), "content-marks-"));
  t.after(() => rmSync(out, { recursive: true, force: true }));
  const dir = join(out, "launch-2"), none = join(out, "none");
  const said = await keepMissingMark({ dir, marks: none, appLog: none, windows: async () => { throw new Error("no socket"); }, picture: () => false });
  assert.equal(said, `its window state couldn't be read; windows.json in ${dir}`);
  assert.match(readFileSync(join(dir, "windows.json"), "utf8"), /no socket/);
  const noPicture = await keepMissingMark({ dir, marks: none, appLog: none, windows: async () => null, picture: () => { throw new Error("capture failed"); } });
  assert.equal(noPicture, `its window state couldn't be read; windows.json in ${dir}; window.png: capture failed`);
  const blocked = join(out, "a-file");
  writeFileSync(blocked, "");
  const nothing = await keepMissingMark({ dir: join(blocked, "launch-3"), marks: none, appLog: none, windows: async () => null, picture: () => false });
  assert.match(nothing, /^its window state couldn't be read; nothing could be kept; folder: .+; windows\.json: /);
});
