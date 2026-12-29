import assert from "node:assert/strict";
import { test } from "node:test";
import { app, block, files, matches, production, read, rust, state, ui } from "../../../scripts/lib/gpui-source.mjs";

const routes = `${ui}/tests/command_routes.rs`;
const named = Object.fromEntries([...read(`${state}/commands.rs`).matchAll(/^\s+(\w+) = "(\w+)",$/gm)].map(([, name, id]) => [id, name]));
const inMenu = (code) => [...matches(code, /\bprofiles::entries\([^,]+,\s*"(\w+)"/g), ...matches(code, /[\w)\]]\s*\.command\(\s*"(\w+)"\s*\)/g)].map((id) => named[id] ?? id);
const rest = (code, from) => {
  let at = from;
  for (let depth = 1; at < code.length; at++) if ((depth += { "(": 1, ")": -1 }[code[at]] ?? 0) === 0) break;
  return code.slice(from, at);
};
const inIds = (code) => [...code.matchAll(/format!\(\s*"\{\}:\{(\w*)\}"\s*,\s*Command::(\w+)\.id\(\)/g)].filter((found) =>
  /profile/i.test(found[1] + rest(code, found.index + found[0].length))).map(([, , name]) => name);

test("commands sent with a profile are found in every form", () => {
  for (const receiver of ["p", "entry", "profile", "context.profiles[0]", "current()", "profile\n    "]) assert.deepEqual(inMenu(`${receiver}.command("newTab").item()`), ["NewTab"], receiver);
  assert.deepEqual(inMenu('profiles::entries(&context.profiles, "newTab")'), ["NewTab"]);
  assert.deepEqual(inMenu('command("New Tab", "newTab").item()'), [], "an entry without a profile");
  for (const given of ['"{}:{profile}", Command::NewTab.id()', '"{}:{}", Command::NewTab.id(), profile', '\n    "{}:{}",\n    Command::NewTab.id(),\n    window.profile_id.as_str(),\n', '"{}:{id}", Command::NewTab.id(), id = profile.id']) {
    assert.deepEqual(inIds(`let id = format!(${given});`), ["NewTab"], given);
  }
  for (const given of ['"{}:{}", Command::NewTab.id(), variant.arg', '"{}:{digit}", Command::NewTab.id()']) assert.deepEqual(inIds(`format!(${given}); let profile = 1;`), [], given);
});

test("every command a menu or shortcut sends with a profile is tested to open or act in that profile (#18526)", () => {
  const menus = files("crates/engine/src/macos", (path) => /(?:dock_menu|\/menu)(?:\/|\.rs$)/.test(path)).map((path) => production(read(path)));
  const owners = menus.flatMap((code) => matches(code, /\bimpl (\w+) \{(?:(?!\nimpl )[\s\S])*?\bfn command\(&self\b/g));
  assert.deepEqual(owners, ["ProfileEntry"], "in the menus, .command(…) always sends a profile");
  const sent = [...new Set([...menus.flatMap(inMenu), ...[ui, state, app].flatMap(rust).flatMap((path) => inIds(production(read(path))))])].sort();
  for (const known of ["MoveTabToProfile", "NewLittleArdia", "NewWindow", "SwitchProfile"]) assert.ok(sent.includes(known), `this check no longer finds ${known}`);
  const tested = matches(block(read(routes), /const COMMANDS_WITH_A_PROFILE: \[Command; \d+\] = \[([^\]]*)\]/, "COMMANDS_WITH_A_PROFILE"), /Command::(\w+)/g).sort();
  assert.deepEqual(tested, sent, `add the command to COMMANDS_WITH_A_PROFILE in ${routes}, and read its argument where the window runs it`);
  const arms = production(read(`${ui}/window/commands.rs`));
  for (const [name, kind] of [["NewWindow", "Main"], ["NewLittleArdia", "LittleArdia"]]) assert.match(arms, new RegExp(`Command::${name} => \\{?\\s*self\\.open_window\\(WindowKind::${kind}, arg,`), `${name} passes the chosen profile on`);
  assert.match(production(read(`${ui}/window/open_window.rs`)), /fn open_window\([\s\S]*?let profile = self\s*\.chosen_profile\(chosen\)/);
});
