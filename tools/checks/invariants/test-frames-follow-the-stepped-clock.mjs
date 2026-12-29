import assert from "node:assert/strict";
import { test } from "node:test";
import { read, rustFns, ui, withoutComments } from "../../../scripts/lib/gpui-source.mjs";

const waitsInRealTime = ["creep", "open_peek_fully", "settle_peek"];
const sleepsOnAnyClock = (source) =>
  rustFns(withoutComments(source))
    .filter(({ body }) => /\bsleep\s*\(/.test(body) && !/\bmotion_clock::stepped\(\)/.test(body))
    .map(({ name }) => name)
    .sort();

test("shared test helpers step a held motion clock instead of sleeping (#19015)", () => {
  assert.deepEqual(
    sleepsOnAnyClock(read(`${ui}/tests/support.rs`)),
    waitsInRealTime,
    "pass a frame with pass_frame(), which advances a held SteppedClock; drop a helper from waitsInRealTime once it no longer sleeps",
  );
});

test("the sleeping-helper check knows both shapes", () => {
  assert.deepEqual(sleepsOnAnyClock("pub fn settle() {\n    std::thread::sleep(FRAME);\n}\n"), ["settle"]);
  assert.deepEqual(
    sleepsOnAnyClock("fn pass_frame() {\n    if motion_clock::stepped() {\n        motion_clock::advance(FRAME);\n    } else {\n        std::thread::sleep(FRAME);\n    }\n}\n"),
    [],
  );
});
