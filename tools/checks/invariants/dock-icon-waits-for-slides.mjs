import assert from "node:assert/strict";
import { test } from "node:test";
import { app, functionBody, production, read, rust } from "../../../scripts/lib/gpui-source.mjs";

const bodyOf = (path, name) => functionBody(production(read(`${app}/${path}`)), name) ?? assert.fail(`${path} has no function ${name}: name the one that does its work now`);

test("the Dock icon is only drawn after asking whether a sidebar slides", () => {
  const dock = `${app}/app_icon_choice/macos.rs`;
  const setters = rust("crates").filter((path) => /\bsetApplicationIconImage\b/.test(production(read(path))));
  assert.deepEqual(setters, [dock], "drawing the Dock icon takes two to three frames, so only set_app_icon does it");
  const draws = bodyOf("app_icon_choice/macos.rs", "draw_dock");
  assert.match(draws, /set_app_icon\(Some\(&icon_image\([^)]*DOCK_ICON_POINTS\)/, "at 512 points AppKit first scales the icon up to 1024 pixels, which makes drawing it about four times slower");
  assert.match(draws, /\.draw_once_still\([^;]*\bsliding\b/, "a tinted icon waits for the slide");
  assert.doesNotMatch(draws.replace(/None => show_untinted\(fallback\)/, ""), /\bshow_untinted\(/, "worker failure must use the same queued draw as missing pixels");
  const elsewhere = production(read(dock)).replace(draws, "").replace(bodyOf("app_icon_choice/macos.rs", "show_untinted"), "");
  assert.doesNotMatch(elsewhere, /(?<!fn )\b(?:set_app_icon|show_untinted)\(/, "only draw_dock and its show_untinted draw the Dock icon");
  assert.doesNotMatch(bodyOf("app_icon_choice/macos.rs", "show"), /set_app_icon\(|show_untinted\(/, "a shortcut starts its slide after the pump that asks for the icon, so the look happens on a later turn");
});

test("the menu bar and the Dock icon wait for the same slides", () => {
  assert.match(bodyOf("shell/menu.rs", "menu_waits_for_pager"), /let Some\(wait\) = slide_recheck_after\(&self\.coordinator, state, SLIDE_RECHECK\) else[\s\S]*\.timer\(wait\)/);
  assert.match(bodyOf("host_window/mod.rs", "slides_on_screen"), /slide_recheck_after\(coordinator, state, Duration::ZERO\)\.is_some\(\)/);
  assert.match(bodyOf("host_window/mod.rs", "slide_recheck_after"), /paging\(window\.as_str\(\)\) && is_shown_on_screen\(coordinator, window\)/);
  assert.match(bodyOf("app_icon_theme.rs", "sync_app_icon_theme"), /slides_on_screen\(&app, &app\.store\.snapshot\(\)\)[\s\S]*sync_theme\(self\.app_icon_theme_seed\(\), sliding\)/);
  assert.match(bodyOf("app_icon_theme.rs", "sync_theme"), /\bshow_default\(sliding\)/);
  assert.match(bodyOf("app_icon_choice/mod.rs", "show_default"), /\bplatform::show\("default", sliding\)/);
  const choice = "app_icon_choice/macos.rs";
  assert.match(bodyOf(choice, "apply"), /^\W*show\(id, \|\| false\);/, "an icon picked in Settings never waits");
});
