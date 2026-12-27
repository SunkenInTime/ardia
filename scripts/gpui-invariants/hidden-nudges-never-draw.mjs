import assert from "node:assert/strict";
import { test } from "node:test";
import { functionBody, production, read } from "../lib/gpui-source.mjs";

const DRAWS = /\b(?:redraw_this_turn|draw_this_turn|request_redraw|refresh|notify|draw)\(/;

test("a hidden window is given the frame it asked for and never a draw it didn't (#18081)", () => {
  for (const [file, name] of [
    ["crates/ardia-app/src/host_window/macos.rs", "request_hidden_frame"],
    ["crates/ardia-app/src/hidden_frames.rs", "request_frame"],
    ["crates/ardia-app/src/hidden_frames.rs", "nudge_on_demand"],
    ["third_party/gpui/gpui/src/window.rs", "serve_frame_this_turn"],
  ]) {
    const body = functionBody(production(read(file)), name);
    assert.ok(body, `${name} moved out of ${file}: update this check`);
    assert.doesNotMatch(body, DRAWS, `${name} marks the window dirty: a check that waits for the next frame then draws, presents and asks again, 60 times a second`);
  }
  assert.match(functionBody(production(read("crates/ardia-app/src/host_window/macos.rs")), "request_hidden_frame"), /window\.serve_frame_this_turn\(\)/);
  assert.match("window.redraw_this_turn();", DRAWS);
});
