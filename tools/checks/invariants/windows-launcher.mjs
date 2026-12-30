import assert from "node:assert/strict";
import { test } from "node:test";
import { app, functionBody, maskLiterals, production, read } from "../../../scripts/lib/gpui-source.mjs";

test("the standalone Windows launcher waits for interrupted children and returns their status", () => {
  const launcher = maskLiterals(production(read(`${app}/plugins/programs/os/dispatch.rs`)));
  assert.match(launcher, /matches!\(event, CTRL_C_EVENT \| CTRL_BREAK_EVENT\)/);
  assert.match(functionBody(launcher, "main"), /SetConsoleCtrlHandler\(wait_for_child, 1\)[\s\S]*Command::new\(program\)[\s\S]*\.status\(\)\?[\s\S]*exit\(status\.code\(\)/);
});
