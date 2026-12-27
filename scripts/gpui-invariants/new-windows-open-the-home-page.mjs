import assert from "node:assert/strict";
import { test } from "node:test";
import { app, production, read, rust, ui } from "../lib/gpui-source.mjs";

const OPENS = "Action::OpenWindow {";
const LITERAL = /\bb?r(#*)"[\s\S]*?"\1|"(?:\\[\s\S]|[^"\\])*"|'(?:\\.|[^'\\\n])'/g;
const onlyInTests = /\/(?:regressions|cases|conformance|test_support)\.rs$/;
const tabsMoveIn = {
  [`${ui}/bookmarks_bar/groups.rs`]: 1,
  [`${ui}/window/commands.rs`]: 1,
  [`${app}/menu_bridge/commands.rs`]: 1,
  [`${app}/import_run/session_tabs.rs`]: 2,
};
const kindFromElsewhere = {
  [`${ui}/window/open_window.rs`]: 1,
  [`${app}/events_pump.rs`]: 1,
};

function fields(code, from) {
  const found = [""];
  for (let at = from, depth = 0; at < code.length; at++) {
    if ("({[".includes(code[at])) depth++;
    if (")}]".includes(code[at]) && --depth < 0) break;
    if (code[at] === "," && depth === 0) found.push("");
    else found[found.length - 1] += code[at];
  }
  return new Map(found.map((field) => /^\s*(\w+)\s*(?::([\s\S]*))?$/.exec(field)).filter(Boolean).map(([, name, value]) => [name, (value ?? name).trim()]));
}

function emptyWindows(source) {
  const code = source.replace(LITERAL, (literal) => " ".repeat(literal.length));
  const starts = code.split(OPENS).slice(0, -1).reduce((all, part) => [...all, (all.at(-1) ?? 0) + part.length + OPENS.length], []);
  return starts.map((from) => fields(code, from)).filter((given) => given.get("url") === "None" && !/^(?:\w+::)*WindowKind::(?!Main\b)\w+$/.test(given.get("kind"))).length;
}

test("an empty normal window is recognized however it is written", () => {
  for (const literal of [
    "kind: WindowKind::Main, profile: None, url: None, frame: None",
    "kind: ardia_state::windows::WindowKind::Main, profile: Some(work.clone()), url: None, frame: None,",
    "url: None, frame: None, profile: at(|w| { w.id }, 1), kind: WindowKind::Main",
    "kind, profile, url: None, frame: None",
    "url: None, kind, profile, frame",
    'kind: WindowKind::Main, profile: Some(ProfileId::new("work")), url: None, frame: None',
    'kind: WindowKind::Main, profile: Some(ProfileId::new("work)")), url: None, frame: None',
    String.raw`kind: WindowKind::Main, profile: named("a \" } b", r#"c" }, url: Some(d)"#, '}'), url: None, frame: None`,
    "kind: if private { WindowKind::Incognito } else { WindowKind::Main }, profile, url: None, frame",
  ]) assert.equal(emptyWindows(`let kind = WindowKind::Main; store.dispatch(${OPENS} ${literal} });`), 1, literal);
  for (const literal of [
    "kind: WindowKind::Main, profile, url: Some(url), frame: None",
    "kind, profile, url, frame: None",
    'kind: WindowKind::Main, profile: Some(ProfileId::new("work)")), url: Some(url), frame: None',
    'kind: WindowKind::Main, profile: named(", url: None, "), url, frame: None',
    "url: None, profile, kind: WindowKind::LittleArdia, frame: None",
    "kind: ardia_state::windows::WindowKind::Incognito, profile, url: None, frame: None",
  ]) assert.equal(emptyWindows(`store.dispatch(${OPENS} ${literal} }); let url = None;`), 0, literal);
});

test("a new window opens the New tab page address, unless tabs move into it (#18545)", () => {
  const found = [ui, app].flatMap(rust).filter((path) => !onlyInTests.test(path)).map((path) => [path, emptyWindows(production(read(path)))]).filter(([, count]) => count > 0);
  assert.deepEqual(Object.fromEntries(found), { ...tabsMoveIn, ...kindFromElsewhere }, "open it with open_home_window, which picks the address or an extension's New Tab page");
  assert.match(read(`${ui}/window/open_window.rs`), /if kind == WindowKind::Main \{\s*self\.host\.open_home_window\(profile\);[\s\S]*?return;\s*\}\s*self\.dispatch\(\s*Action::OpenWindow/, "only other kinds reach the empty window there");
});
