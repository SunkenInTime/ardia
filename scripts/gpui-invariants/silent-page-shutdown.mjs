import assert from "node:assert/strict";
import { test } from "node:test";
import { read } from "../lib/gpui-source.mjs";

test("only Chromium can end the renderer of a silent page (#18917)", () => {
  const leaving = read("crates/ardia-app/src/coordinator/leaving.rs");
  assert.doesNotMatch(leaving, /ac_tasks_list|processes_of_only|end_child|SIGKILL|TerminateProcess/);
  assert.match(leaving, /TabCommand::EndSilentPage \{ document \}/);
  for (const os of ["unix", "windows"]) {
    assert.doesNotMatch(read(`crates/ardia-app/src/ending/${os}.rs`), /end_child|OpenProcess|SIGKILL/);
  }
  const bridge = read("engine/ardiacore/src/ardia/core/ac_tab_bridge.mm");
  assert.match(bridge, /leave_document_ = .*GetWeakDocumentPtr\(\)/);
  assert.match(bridge, /bridge->LeaveQuestionShown\(\);\s+\[bridge->tab\(\) notify:@selector\(tabDidShowQuestion:/);
  const shutdown = read("engine/ardiacore/src/ardia/core/ac_tab_bridge_leaving.mm");
  assert.match(shutdown, /FastShutdownIfPossible\(1, true\)/);
});
