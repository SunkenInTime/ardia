import assert from "node:assert/strict";
import { test } from "node:test";
import { app, functionBody, production, read } from "../../../scripts/lib/gpui-source.mjs";

const schedule = production(read(`${app}/updater/schedule.rs`));
const mac = production(read(`${app}/updater/macos.rs`));

test("a scheduled update check starts only after macOS's settings service answered on a worker (#17589)", () => {
  const due = functionBody(schedule, "scheduled_tick");
  assert.match(due, /\bwhen_settings_answer\(\s*generation,\s*unless_an_answer_waits\(platform::ASK_SETTINGS\),\s*on_worker,/);
  assert.doesNotMatch(due, /\.tick\(\)|\bUPDATER\b/, "the check itself runs in tick_now");
  assert.deepEqual(schedule.match(/\btick_now\b/g), ["tick_now", "tick_now"], "only scheduled_tick names tick_now");
  assert.match(mac, /pub const ASK_SETTINGS: Option<fn\(\)> = Some\(ask_settings\);/);
});

test("the question never touches Ardia's own settings, or every read on the main thread would wait with it", () => {
  const ask = functionBody(mac, "ask_settings");
  assert.match(ask, /CFPreferencesCopyAppValue\(/);
  assert.match(ask, /format!\("dev\.ardia\.asks\.\{\}\.\{nth\}", std::process::id\(\)\)/, "a name that was asked before is answered from memory");
  assert.doesNotMatch(ask, /\bdefaults\(\)|set_default|setObject|SetAppValue|Synchronize/);
});
