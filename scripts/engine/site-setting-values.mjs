#!/usr/bin/env node

import { existsSync, readFileSync, realpathSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const HELP = `Writes spec/engine/site-setting-values.json: which of Allow, Block and Ask the pinned Chromium takes for each site
setting in ac_site_settings.cc, read from Chromium's content_settings_registry.cc. Run it after a Chromium bump or when
that list changes. scripts/gpui-invariants/site-setting-values.mjs fails until it matches both.

  node scripts/engine/site-setting-values.mjs`;

const at = (path) => new URL(`../../${path}`, import.meta.url);
const FILE = "spec/engine/site-setting-values.json";

export const siteSettingTypes = (source) => Object.fromEntries([...source.matchAll(/\{"(\w+)", ContentSettingsType::(\w+)\}/g)].map(([, name, type]) => [name, type]));
export const pinnedChromium = (env) => env.match(/^export CHROMIUM_VERSION=(\S+)$/m)[1];

export function valuesIn(registry, type) {
  const call = registry.split(/\bRegister\(/).find((part) => new RegExp(`^\\s*ContentSettingsType::${type},`).test(part));
  const valid = call?.match(/\/\*\s*valid_settings=\s*\*\/\s*\{([^}]*)\}/)?.[1];
  if (!valid) throw new Error(`content_settings_registry.cc doesn't say which values ${type} takes`);
  return ["allow", "block", "ask"].filter((value) => valid.includes(`CONTENT_SETTING_${value.toUpperCase()}`));
}

async function main() {
  if (process.argv.length > 2) return console.log(HELP);
  const chromium = pinnedChromium(readFileSync(at("engine/patches/build/env.sh"), "utf8"));
  const url = `https://chromium.googlesource.com/chromium/src/+/refs/tags/${chromium}/components/content_settings/core/browser/content_settings_registry.cc?format=TEXT`;
  const reply = await fetch(url);
  if (!reply.ok) throw new Error(`${url}: ${reply.status}`);
  const registry = Buffer.from(await reply.text(), "base64").toString("utf8");
  const types = siteSettingTypes(readFileSync(at("engine/chromium/src/chrome/browser/ardia/ac_site_settings.cc"), "utf8"));
  const lines = Object.entries(types).map(([name, type]) => `    ${JSON.stringify(name)}: { "type": ${JSON.stringify(type)}, "takes": ${JSON.stringify(valuesIn(registry, type)).replaceAll(",", ", ")} }`);
  writeFileSync(at(FILE), `{\n  "chromium": ${JSON.stringify(chromium)},\n  "settings": {\n${lines.join(",\n")}\n  }\n}\n`);
  console.log(`wrote ${FILE} for Chromium ${chromium}`);
}

if (process.argv[1] && existsSync(process.argv[1]) && realpathSync(process.argv[1]) === realpathSync(fileURLToPath(import.meta.url))) await main();
