import assert from "node:assert/strict";
import { readdirSync } from "node:fs";
import { isAbsolute } from "node:path";
import { types } from "node:util";
import { session } from "../../../../scripts/lib/instance.mjs";
import { DEMO_SETTINGS } from "../fixes/sessions-lib.mjs";
import { favicon } from "./icons.mjs";
import { CHROME_PRESETS, travel, studio, research } from "./workspaces.mjs";

export const url = key => `http://${key}.example/`;

export function sceneNames() {
  return readdirSync(new URL("./scenes/", import.meta.url))
    .filter(file => file.endsWith(".mjs")).map(file => file.slice(0, -4)).sort();
}

export function seed({
  spaces = [travel, studio, research], chrome = CHROME_PRESETS.arcSidebar, settings,
  extraTabs = [], extraGroups = [], liveFolders, skipWaitPage,
} = {}) {
  const tabs = [];
  const groups = [];
  const activeTabIds = {};
  const now = Date.now();
  const profiles = spaces.map(({ id, name, color, icon, theme, tiles = [], pins = [], folder, pages = [] }) => {
    const active = pages[0]?.key ?? extraTabs.find(tab => (tab.profileId ?? spaces[0].id) === id)?.id;
    if (active) activeTabIds[id] = active;
    else if (!skipWaitPage) throw new Error(`Missing active page in ${id}`);
    function add({ key, title, icon }, extra) {
      tabs.push({ id: key, profileId: id, url: url(key), title, favicon: favicon(icon), createdAt: now, lastActiveAt: now, ...extra });
    }
    for (const tile of tiles) add(tile, { pinned: true, pinnedUrl: url(tile.key) });
    if (folder) {
      const groupId = id + "-folder";
      groups.push({ id: groupId, windowId: "w1", profileId: id, name: folder.name, icon: null, color: null,
        collapsed: true, pinned: true, tabIds: folder.sites.map(site => site.key), createdAt: now });
      for (const site of folder.sites) add(site, { groupId });
    }
    for (const pin of pins) add(pin, { pinned: true, pinnedAsRow: true, pinnedUrl: url(pin.key) });
    for (const page of pages) add(page);
    return { id, name, icon, color, shareTopApps: false, theme };
  });
  return session({
    profiles, tabs: [...tabs, ...extraTabs], groups: [...groups, ...extraGroups],
    ...(liveFolders === undefined ? {} : { liveFolders }),
    windows: [{ frame: [68, 46, 1376, 860], activeTabIds }],
    settings: { ...DEMO_SETTINGS, cliControl: true, appearance: "dark", spacesFollowAppearance: false, showProfileDots: true,
      glassTintWithTheme: true, glassTintAmount: 0.22, restoreSession: true, warnBeforeClosingWindow: false, ...chrome, ...settings },
  });
}

export function sceneFiles(scene) {
  const files = { ...scene.files, ...scene.extraFiles };
  for (const [path, value] of Object.entries(files)) {
    assert.ok(!isAbsolute(path) && !path.includes("\0") && !path.split(/[\\/]/).some(part => ["", ".", ".."].includes(part)),
      `Invalid scratch file path: ${path}`);
    assert.ok(typeof value === "string" || (value && typeof value === "object"), `Invalid fixture: ${path}`);
  }
  JSON.stringify(files);
  return files;
}

export function validateScene(name, scene) {
  assert.ok(Number.isFinite(scene?.poster) && scene.poster >= 0, "Expected a non-negative poster time");
  assert.ok(types.isAsyncFunction(scene.act), "Expected async act()");
  if (scene.setup !== undefined) assert.equal(typeof scene.setup, "function", "Expected setup()");
  if (scene.clipAlt !== undefined) assert.ok(typeof scene.clipAlt === "string" && scene.clipAlt.trim(), "Expected descriptive clipAlt");
  if (scene.captureWindow !== undefined) assert.ok(["settings", "import", "little"].includes(scene.captureWindow), "Invalid captureWindow");
  for (const key of ["skipWaitPage", "peekCuts"]) {
    if (scene[key] !== undefined) assert.equal(typeof scene[key], "boolean", key);
  }
  for (const key of ["spaces", "extraTabs", "extraGroups", "extraArgs"]) {
    if (scene[key] !== undefined) assert.ok(Array.isArray(scene[key]), key);
  }
  for (const key of ["chrome", "settings", "files", "extraFiles", "env", "extraEnv"]) {
    if (scene[key] !== undefined) assert.ok(scene[key] && typeof scene[key] === "object" && !Array.isArray(scene[key]), key);
  }
  for (const arg of scene.extraArgs ?? []) assert.equal(typeof arg, "string", "extraArgs");
  for (const key of Object.keys({ ...scene.env, ...scene.extraEnv })) {
    assert.ok(!["ARDIA_DATA_DIR", "ARDIA_BACKGROUND", "HOME", "CFFIXED_USER_HOME"].includes(key), `Reserved environment variable: ${key}`);
  }
  sceneFiles(scene);
  const result = seed(scene);
  const { profiles, profileOrder, windows, tabs, groups } = result;
  assert.deepEqual(windows[0].frame, [68, 46, 1376, 860]);
  assert.equal(Object.keys(profiles).length, profileOrder.length, "Duplicate profile id");
  for (const profile of Object.values(profiles)) {
    assert.ok(profile.id && profile.name, "Missing profile id or name");
    if (name !== "profile-switcher") assert.equal(profile.icon, undefined, "Only profile-switcher may set a profile icon");
  }
  for (const items of [tabs, groups]) {
    assert.equal(new Set(items.map(item => item.id)).size, items.length, "Duplicate tab or group id");
    for (const item of items) assert.ok(item.id && Object.hasOwn(profiles, item.profileId), `Invalid tab or group: ${item.id}`);
  }
  const first = windows[0];
  if (!scene.skipWaitPage) {
    const active = tabs.find(tab => tab.id === first.activeTabIds[first.profileId] && tab.profileId === first.profileId);
    assert.ok(active?.url && active.title, "Missing active tab");
  }
  return result;
}
