import assert from "node:assert/strict";
import { test } from "node:test";
import { app, functionBody, production, read, rust, rustFns } from "../../../scripts/lib/gpui-source.mjs";

const CLOSE = /\.(?:close_unless_in_use|close_group_unless_in_use)\(/;
const TABS_LEFT = /\blet (\w+) = [^;]*\.without_unsaved_work\([^;]*;(?:(?!\b\1 =(?!=))[\s\S])*\.close_unless_in_use\(&\1\)/;
const GROUP_FREE = /(?:\bif|&&)\s+self\.group_holds_nothing\([^;{}]*\)\s*&&\s*\w+\.close_group_unless_in_use\(/;
const closes = (body) => [...body.matchAll(new RegExp(CLOSE, "g"))].length;
const unasked = (code) => rustFns(code)
  .filter(({ body }) => closes(body) > 0 && !(closes(body) === 1 && (TABS_LEFT.test(body) || GROUP_FREE.test(body))))
  .map(({ name }) => name);

test("a tab nobody closed is asked about unsaved work before Ardia closes it (#18235)", () => {
  const sources = rust(app)
    .filter((path) => !/(?:^|[/_])tests?(?:\.rs|\/)/.test(path))
    .map((path) => ({ path, code: production(read(path)) }));
  const closing = sources.filter(({ code }) => CLOSE.test(code));
  assert.ok(closing.length >= 2, "the automatic closes moved: point this check at them");
  assert.deepEqual(closing.flatMap(({ path, code }) => unasked(code).map((name) => `${path} ${name}`)), [],
    "close only what LiveHub::without_unsaved_work or AppCoordinator::without_unsaved_work gives back, one close for each question");
  assert.match(functionBody(production(read(`${app}/calendar/meeting_groups.rs`)), "group_holds_nothing"), /\.without_unsaved_work\(/);
  assert.match(functionBody(production(read(`${app}/live/mod.rs`)), "start_live"), /\.ask_before_closing\(self\.weak\(\)\)[\s\S]*hub\.start\(\)/);
});

test("the check sees a close that doesn't ask, asks too late or ignores the answer", () => {
  const body = (lines) => `impl A {\n    fn sweep(&self) {\n        ${lines}\n    }\n}\n`;
  assert.deepEqual(unasked(body("store.close_unless_in_use(&tabs);")), ["sweep"]);
  assert.deepEqual(unasked(body("store.close_unless_in_use(&tabs); hub.without_unsaved_work(tabs);")), ["sweep"]);
  assert.deepEqual(unasked(body("hub.without_unsaved_work(tabs); store.close_unless_in_use(&tabs);")), ["sweep"]);
  assert.deepEqual(unasked(body("let left = hub.without_unsaved_work(tabs.clone()); store.close_unless_in_use(&tabs);")), ["sweep"]);
  assert.deepEqual(unasked(body("let tabs = hub.without_unsaved_work(tabs); let tabs = all; store.close_unless_in_use(&tabs);")), ["sweep"]);
  assert.deepEqual(unasked(body("let mut tabs = hub.without_unsaved_work(tabs); tabs = all; store.close_unless_in_use(&tabs);")), ["sweep"]);
  assert.deepEqual(unasked(body("if !self.group_holds_nothing(group) && store.close_group_unless_in_use(&group.id) {}")), ["sweep"]);
  assert.deepEqual(unasked(body("if self.group_holds_nothing(group) && false || store.close_group_unless_in_use(&group.id) {}")), ["sweep"]);
  assert.deepEqual(unasked(body("self.group_holds_nothing(group); store.close_group_unless_in_use(&group.id);")), ["sweep"]);
  assert.deepEqual(unasked(body("let tabs = hub.without_unsaved_work(tabs); store.close_unless_in_use(&tabs); store.close_unless_in_use(&all);")), ["sweep"]);
  assert.deepEqual(unasked(body("let tabs = hub.without_unsaved_work(tabs); store.close_unless_in_use(&tabs);")), []);
  assert.deepEqual(unasked(body("if self.group_holds_nothing(&state, group, now) && store.close_group_unless_in_use(&group.id) == Ok(true) {}")), []);
});
