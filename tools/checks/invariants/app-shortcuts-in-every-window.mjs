import assert from "node:assert/strict";
import { test } from "node:test";
import { block, functionBody, matches, production, read, rust, ui } from "../../../scripts/lib/gpui-source.mjs";

const OWN_HANDLER = new Set(["BrowserWindowView", "LittleArdiaWindowView", "SettingsWindowView"]);
const NO_SHORTCUTS = {
  AlertView: "a question waits for its answer",
  IntroWindowView: "it plays the film and hands over to Welcome",
  LittleSearchView: "it closes as soon as another window is used",
};
const sources = () => rust(ui).map((path) => ({ path, code: production(read(path)) }));
const openedViews = (code) => [...code.matchAll(/\.open_window\(/g)].flatMap(({ index }) =>
  code.slice(index).match(/\b(\w+View)::(?:new|open)\b/)?.[1] ?? []);

test("every window Ardia opens listens to the app-wide shortcuts (#17156)", () => {
  const all = sources();
  const views = new Set(all.flatMap(({ code }) => openedViews(code)));
  assert.ok(views.size >= 8, `only ${[...views]} were found`);
  const drawn = (view) => all.filter(({ code }) => new RegExp(`\\bimpl Render for ${view}\\b`).test(code)).map(({ code }) => code).join("\n");
  const deaf = [...views].filter((view) => !NO_SHORTCUTS[view] && !OWN_HANDLER.has(view) && !/\bapp_shortcuts::listen\(/.test(drawn(view)));
  assert.deepEqual(deaf, [], "wrap the window's root in window::app_shortcuts::listen, or its shortcuts do nothing on Windows and Linux");
  for (const view of OWN_HANDLER) assert.match(drawn(view), /\.on_action\(cx\.listener\(Self::on_run_command\)\)/, view);
  assert.deepEqual(Object.keys(NO_SHORTCUTS).filter((view) => !views.has(view)), [], "remove windows that are gone");
});

test("every utility window hands the shortcuts it doesn't use itself to the app", () => {
  const kinds = matches(block(read(`${ui}/host.rs`), /pub enum UtilityWindowKind \{([^}]*)\}/, "UtilityWindowKind"), /(\w+),/g);
  assert.ok(kinds.includes("Import") && kinds.length >= 5);
  const all = sources().map(({ code }) => code).join("\n");
  const handing = matches(all, /const WINDOW: UtilityWindowKind = UtilityWindowKind::(\w+);/g);
  assert.deepEqual(kinds.filter((kind) => !["Settings", "Intro"].includes(kind) && !handing.includes(kind)), []);
  assert.match(production(read(`${ui}/settings/passed_on.rs`)), /app_shortcuts::pass_on\(/);
  const run = functionBody(production(read(`${ui}/window/app_shortcuts.rs`)), "run");
  assert.match(run, /cx\.propagate\(\)/, "a shortcut nothing here can run goes on to the Mac's menu bar");
});

test("the rule finds the window each call opens", () => {
  assert.deepEqual(openedViews("cx.open_window(options, move |window, cx| {\n  cx.new(|cx| NewThingView::new(host, window, cx))\n})"), ["NewThingView"]);
});
