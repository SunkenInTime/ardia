import assert from "node:assert/strict";
import { test } from "node:test";
import { read } from "../lib/gpui-source.mjs";

const ENGINE = "engine/chromium/src/chrome/browser/ardia/ac_site_settings.cc";
const LINUX_WEB_INTERFACE = "engine/ardiacore-linux/src/ardia/linux/ac_linux_site_controls.cc";
const SOCKET = "crates/ardia-app/src/control_ops/sites.rs";
const SETTINGS = "crates/ardia-ui/src/settings/data.rs";
const SITE_MENU = "crates/ardia-ui/src/site/model.rs";
const NOT_IN_SETTINGS = ["cameraPanTiltZoom", "idleDetection", "keyboardLock", "pointerLock", "sensors"];
const BEHIND_IN_LINUX_WEB_INTERFACE = ["autoPictureInPicture"];

const typesIn = (path, declaration, entry) => {
  const found = declaration.exec(read(path));
  assert.ok(found, `${path} no longer declares ${declaration.source}`);
  const types = [...found[1].matchAll(entry)].map((match) => match[1]);
  assert.ok(types.length > 5, `${path}: only ${types.length} site setting types were read`);
  assert.equal(new Set(types).size, types.length, `${path} lists a site setting type twice`);
  return types.sort();
};
const engineTypes = () => typesIn(ENGINE, /SettingType kTypes\[\] = \{([\s\S]*?)\n\};/, /\{"(\w+)",/g);

test("every site setting the engine keeps can be changed over the control socket and is in or left out of Settings on purpose (#18097)", () => {
  const engine = engineTypes();
  const socket = typesIn(SOCKET, /const SETTING_TYPES: \[&str; \d+\] = \[([\s\S]*?)\];/, /"(\w+)"/g);
  assert.deepEqual(socket, engine, `sites.set in ${SOCKET} takes the types of ${ENGINE}`);
  const settings = typesIn(SETTINGS, /const SITE_SETTINGS: \[\(&str, &str\); \d+\] = \[([\s\S]*?)\];/, /\("(\w+)",/g);
  assert.deepEqual([...settings, ...NOT_IN_SETTINGS].sort(), engine, `SITE_SETTINGS in ${SETTINGS} shows a new type, or NOT_IN_SETTINGS names it`);
  const menu = typesIn(SITE_MENU, /const SITE_PERMISSIONS: \[SitePermission; \d+\] = \[([\s\S]*?)\n\];/, /kind: "(\w+)"/g);
  const webkit = typesIn(SITE_MENU, /const WEBKIT_SITE_SETTINGS: \[&str; \d+\] = \[([\s\S]*?)\];/, /"(\w+)"/g);
  for (const type of [...menu, ...webkit]) assert.ok(engine.includes(type), `${SITE_MENU} names ${type}, which the engine doesn't keep`);
});

test("the Linux engine's web interface takes the site settings the engine keeps, but for the ones known to be behind (#18097)", () => {
  const web = typesIn(LINUX_WEB_INTERFACE, /string_view kSettingTypes\[\] = \{([\s\S]*?)\};/, /"(\w+)"/g);
  assert.deepEqual([...web, ...BEHIND_IN_LINUX_WEB_INTERFACE].sort(), engineTypes(), `kSettingTypes in ${LINUX_WEB_INTERFACE} lists every type, and BEHIND_IN_LINUX_WEB_INTERFACE only shrinks`);
});
