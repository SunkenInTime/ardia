import assert from "node:assert/strict";
import { test } from "node:test";
import { pinnedChromium, siteSettingTypes, valuesIn } from "../../../engine/scripts/site-setting-values.mjs";
import { app, functionBody, production, quoted, read, ui } from "../../../scripts/lib/gpui-source.mjs";

const RULE = `${ui}/site/choices.rs`;
const AGAIN = "run node engine/scripts/site-setting-values.mjs";

test("Ardia offers Ask for exactly the site settings whose Ask the pinned Chromium takes", () => {
  const { chromium, settings } = JSON.parse(read("spec/engine/site-setting-values.json"));
  assert.equal(chromium, pinnedChromium(read("engine/patches/build/env.sh")), AGAIN);
  const recorded = Object.fromEntries(Object.entries(settings).map(([name, { type }]) => [name, type]));
  assert.deepEqual(recorded, siteSettingTypes(read("engine/chromium/src/chrome/browser/ardia/ac_site_settings.cc")), AGAIN);
  for (const [name, { takes }] of Object.entries(settings)) assert.deepEqual(takes.slice(0, 2), ["allow", "block"], name);
  const neverAsks = quoted(production(read(RULE)).match(/const NEVER_ASKS: [^=]+= \[([^\]]*)\]/)[1]);
  assert.deepEqual(neverAsks.toSorted(), Object.keys(settings).filter((name) => !settings[name].takes.includes("ask")).toSorted());
});

test("every place that offers or takes a site setting's value asks the one rule", () => {
  assert.match(functionBody(production(read(RULE)), "site_values_for"), /\bchoices_for\(kind\)/);
  assert.match(functionBody(production(read(`${ui}/settings/subpages/sites.rs`)), "site_page"), /let items = crate::site::choices::site_values_for\(setting\.kind\)/);
  assert.match(production(read(`${ui}/site/menus.rs`)), /\bchoices::choices_for\(kind\)/);
  const socket = production(read(`${app}/control_ops/sites.rs`));
  assert.match(functionBody(socket, "can_hold"), /\bchoices_for\(kind\)/);
  assert.match(functionBody(socket, "set"), /or_done!\(can_hold\(&kind, &value\), done\);[\s\S]*\bwrite_site_setting\(/);
});

test("the values come from the setting's own registration", () => {
  const registry = `Register(ContentSettingsType::SOUND, "sound", CONTENT_SETTING_ASK,
    /*valid_settings=*/{CONTENT_SETTING_ALLOW, CONTENT_SETTING_BLOCK});
  Register(
      ContentSettingsType::SOUND_EXTRA, "extra", CONTENT_SETTING_ALLOW,
      /*valid_settings=*/
      {CONTENT_SETTING_ALLOW, CONTENT_SETTING_ASK, CONTENT_SETTING_BLOCK});`;
  assert.deepEqual(valuesIn(registry, "SOUND"), ["allow", "block"]);
  assert.deepEqual(valuesIn(registry, "SOUND_EXTRA"), ["allow", "block", "ask"]);
  assert.throws(() => valuesIn(registry, "IMAGES"), /doesn't say which values IMAGES takes/);
});
