import assert from "node:assert/strict";
import { test } from "node:test";
import { app, functionBody, production, read, withoutComments } from "../../../scripts/lib/gpui-source.mjs";

const hostFile = "engine/windows/src/ardia/win/host.cc";
const pumpFile = `${app}/events_pump.rs`;
const method = (code, name) => new RegExp(`\\nvoid Host::${name}\\([^)]*\\) \\{\\n([\\s\\S]*?)\\n\\}\\n`).exec(code)?.[1] ?? "";

function problems(source) {
  const found = [];
  const host = withoutComments(source(hostFile), hostFile);
  const pressed = method(host, "OnKeyEvent");
  for (const [rule, pattern] of [
    ["only a key going down counts", /event->type\(\) == ui::EventType::kKeyPressed/],
    ["a key something else already took doesn't count", /!event->stopped_propagation\(\)/],
    ["the shared rule decides which keys count", /ardia::desktop_keys::KeyPressesPage\(/],
    ["a held key counts once", /\.repeat = event->is_repeat\(\)/],
    ["the character that follows a key doesn't count again", /\.character = event->is_char\(\)/],
    ["the shown page hears of it", /\bNoteKeyIn\(event\);/],
  ]) {
    if (!pattern.test(pressed)) found.push(`Host::OnKeyEvent: ${rule}`);
  }
  const noted = method(host, "NoteKeyIn");
  if (!/!page->Contains\(/.test(noted)) found.push("Host::NoteKeyIn: a key in docked DevTools is no key in the page");
  if (!/Send\("pagePress", base::DictValue\(\)\.Set\("key", true\)\);/.test(noted)) {
    found.push("Host::NoteKeyIn sends pagePress marked as a key");
  }
  const press = functionBody(production(source(pumpFile)), "note_page_press") ?? "";
  const order = ["self.person_pressed_page(", 'payload.pointer("/data/key")', "return;", "self.select_pressed_half(", "self.page_pressed_in("];
  let at = 0;
  const flat = press.replace(/\s+/g, " ").replace(/ \./g, ".");
  for (const step of order) {
    at = flat.indexOf(step, at);
    if (at < 0) {
      found.push(`note_page_press folds the card, then stops for a key: ${step} is missing or out of order`);
      break;
    }
  }
  return found;
}

test("a key pressed in a Windows page folds the handoff card and does nothing else", () => {
  assert.deepEqual(problems(read), []);
});

test("the check notices every way the key can get lost or do too much", () => {
  const without = (file, from, to = "") => (path) => {
    const text = read(path);
    if (path !== file) return text;
    assert.ok(text.includes(from), `${file} contains ${from}`);
    return text.replace(from, to);
  };
  for (const [file, from, to] of [
    [hostFile, "    NoteKeyIn(event);\n"],
    [hostFile, "!event->stopped_propagation() &&"],
    [hostFile, ".repeat = event->is_repeat(),"],
    [hostFile, 'base::DictValue().Set("key", true)', "base::DictValue()"],
    [pumpFile, '.pointer("/data/key")', '.pointer("/data/other")'],
  ]) {
    assert.equal(problems(without(file, from, to)).length, 1, `${from} matters`);
  }
});
