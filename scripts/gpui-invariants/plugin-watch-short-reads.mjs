import assert from "node:assert/strict";
import { test } from "node:test";
import { files, functionBody, production, read } from "../lib/gpui-source.mjs";

test("a plugin's watched folder that couldn't be read to the end is never compared as if it were whole (#17572)", () => {
  const host = "crates/ardia-app/src/plugins/v3/host/fs";
  const code = production(read(`${host}/watched.rs`));
  assert.doesNotMatch(code, /\.flatten\(\)|Result::ok\b/, "an entry that can't be read makes the read short, and is never just skipped");
  assert.match(functionBody(code, "update") ?? "", /let listed_all = seen\.whole && !seen\.capped;[\s\S]*None if listed_all => None,[\s\S]*is_absence\(&problem\) => None,\s*Err\(_\) => \{\s*self\.whole = false;[\s\S]*changes\(&self\.entries, &now\)/, "a file missing from a list that isn't the whole folder is looked at before it counts as removed, and a failed look asks for another scan");
  const comparing = files("crates/ardia-app/src/plugins/v3/host", (path) => path.endsWith(".rs")).filter((path) => /"removed"/.test(production(read(path))));
  assert.deepEqual(comparing, [`${host}/watched.rs`], "compare watched folders with Watched::update");
  const watch = production(read(`${host}.rs`));
  assert.match(functionBody(watch, "rescan") ?? "", /before\.update\(Seen::at\(&root\), watched::stamp\);\s*\(changed, before\.whole\(\)\)[\s\S]*\n\s*whole\n/, "a scan says whether it was whole, second looks included");
  assert.match(watch, /scan::coalesced\(scan\)/, "so a short one is tried again");
  assert.match(functionBody(watch, "watch") ?? "", /\.emit_waiting\(\s*MODULE,\s*"changed"/, "a change is noted as told, so it waits for a busy plugin instead of being dropped");
  assert.match(functionBody(watch, "watch") ?? "", /&\|\| still_wanted\.strong_count\(\) > 0/, "and only while the plugin still watches");
  const waiting = functionBody(production(read("crates/ardia-shell/src/runtime.rs")), "take_waiting") ?? "";
  assert.match(waiting, /loop \{\s*if [^{]*!wanted\(\)[^{]*\{\s*return Err\(Emitted::Gone\);\s*\}\s*if Self::fits\(/, "a waiting event is checked before it takes the room, so none arrives after unwatch (#17670)");
  assert.match(functionBody(code, "of") ?? "", /if tried == MAX_TRIED_ENTRIES \{\s*seen\.whole = false;\s*break;/, "a scan stops after a limited number of tries and asks for another");
  const socket = functionBody(production(read("crates/ardia-app/src/plugins/v3/host/net/websocket/mod.rs")), "deliver") ?? "";
  assert.match(socket, /^[^;]*ctx\.emit_or_wait\([^;]*\);\s*\}?\s*$/, "a WebSocket message is let in or waits in one step, so a close in between can't drop it");
  const limit = Number(code.match(/MAX_WATCHED_ENTRIES: usize = if cfg!\(test\) \{ \d+ \} else \{ (\d+) \}/)?.[1]);
  assert.ok(read("spec/plugins-v3.md").includes(`at most ${limit.toLocaleString("en-US")} of a folder's entries`), "the spec tells plugins the limit");
});
