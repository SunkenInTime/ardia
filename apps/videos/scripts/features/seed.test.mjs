import assert from "node:assert/strict";
import { test } from "node:test";
import { get } from "node:http";
import { copyFileSync, existsSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { sceneFiles, validateScene } from "./seed.mjs";
import { launchOptions, preflight, publishPair, runBatch, selectBatch, targetWindow, withTake } from "./capture.mjs";
import { overlay } from "./pointer.mjs";
import { wireCategory } from "./wire-clips.mjs";
import { seed, servePages } from "./pages.mjs";
import { CHROME_PRESETS, WORKSPACES } from "./workspaces.mjs";
import peek from "./scenes/peek.mjs";
import spaces from "./scenes/spaces.mjs";
import split from "./scenes/split-view.mjs";
import * as themes from "./themes.mjs";

test("default and pilot sessions use dots, dark Space themes and SVG pins", () => {
  for (const scene of [{}, spaces, split, peek]) {
    const { settings, profiles, tabs, windows } = seed(scene);
    assert.deepEqual(windows[0].frame, [68, 46, 1376, 860]);
    assert.equal(settings.sidebarWidth, scene.chrome?.sidebarWidth ?? 224);
    assert.equal(settings.appearance, "dark");
    assert.equal(settings.spacesFollowAppearance, false);
    assert.equal(settings.glassTintWithTheme, true);
    assert.ok(settings.glassTintAmount > 0);
    assert.equal(settings.showProfileDots, true);
    assert.ok(Object.keys(profiles).length > 1);
    for (const profile of Object.values(profiles)) {
      assert.equal(profile.icon, undefined);
      assert.equal(profile.theme.mode, "dark");
    }
    for (const tab of tabs.filter(tab => tab.pinned)) {
      assert.equal(tab.customIcon, null);
      assert.match(tab.favicon, /^data:image\/svg\+xml;base64,/);
    }
  }
});

test("the five featured looks are distinct and cover all textures", () => {
  const looks = [...spaces.spaces, split.spaces[0], peek.spaces[0]].map(space => space.theme);
  assert.equal(new Set(looks.map(look => JSON.stringify(look.stops))).size, 5);
  assert.deepEqual(new Set(looks.map(look => look.texture)), new Set(["grain", "sand", "denim", "tweed"]));
  for (const look of Object.values(themes)) {
    assert.ok([2, 3].includes(look.stops.length));
    for (const { x, y, color } of look.stops) {
      for (const value of [x, y, ...Object.values(color)]) assert.ok(value >= 0 && value <= 1);
    }
  }
});

test("pilots differ in their active workspace and chrome", () => {
  const sessions = [spaces, split, peek].map(seed);
  assert.deepEqual(sessions.map(s => s.settings.addressBar), ["sidebar", "toolbar", "sidebar"]);
  assert.deepEqual(sessions.map(s => s.windows[0].activeTabIds[s.windows[0].profileId]), ["madeira", "core", "kyoto"]);
  assert.deepEqual(sessions[0].profileOrder.map(id => sessions[0].tabs.filter(t => t.profileId === id && t.pinned && !t.pinnedAsRow).length), [4, 3, 2]);
  assert.equal(sessions[1].groups.filter(group => group.pinned).length, 1);
  assert.equal(sessions[2].settings.pageFrame, 4);
});

test("every workspace has independent sites and valid pins, groups and active tabs", () => {
  const spaces = Object.values(WORKSPACES);
  assert.equal(spaces.length, 8);
  assert.deepEqual(new Set(spaces.map(space => space.tiles.length)), new Set([2, 3, 4, 6]));
  const { tabs, windows, groups } = seed({ spaces });
  assert.equal(new Set(tabs.map(tab => tab.id)).size, tabs.length);
  assert.equal(new Set(tabs.map(tab => tab.url)).size, tabs.length);
  for (const space of spaces) {
    const own = tabs.filter(tab => tab.profileId === space.id);
    const pages = own.filter(tab => !tab.pinned && !tab.groupId);
    assert.ok(pages.length >= 3 && pages.length <= 6);
    assert.equal(windows[0].activeTabIds[space.id], pages[0].id);
    assert.deepEqual(own.filter(tab => tab.pinnedAsRow).map(tab => tab.title), space.pins.map(pin => pin.title));
    const tileIcons = own.filter(tab => tab.pinned && !tab.pinnedAsRow).map(tab => tab.favicon);
    assert.equal(new Set(tileIcons).size, space.tiles.length);
    for (const tab of own) assert.match(tab.favicon, /^data:image\/svg\+xml;base64,/);
  }
  for (const group of groups) {
    assert.ok(group.pinned && group.collapsed);
    assert.deepEqual(group.tabIds, tabs.filter(tab => tab.groupId === group.id && tab.profileId === group.profileId).map(tab => tab.id));
  }
});

test("the dark theme pool and chrome presets respect the capture constraints", () => {
  const dark = Object.values(themes).filter(theme => theme.mode === "dark");
  assert.ok(dark.length >= 10 && dark.length <= 12);
  assert.equal(new Set(dark.map(theme => JSON.stringify(theme.stops))).size, dark.length);
  for (const theme of dark) {
    assert.ok(theme.intensity >= 0.22 && theme.intensity <= 0.82);
    assert.ok(theme.grain >= 0.45 && theme.grain <= 1);
    assert.ok(theme.translucency >= 0.3 && theme.translucency <= 1);
  }
  for (const chrome of Object.values(CHROME_PRESETS)) {
    assert.ok(chrome.sidebarWidth >= 220 && chrome.sidebarWidth <= 244);
    assert.equal(chrome.showProfileDots, true);
    assert.equal(chrome.appearance, "dark");
  }
  assert.equal(split.chrome.selectedTabGlow, "soft");
  assert.equal(split.chrome.elementOutlines, false);
  assert.equal(split.chrome.balancedTopApps, true);
  assert.equal(peek.chrome.roundedCorners, true);
  assert.equal(peek.chrome.selectedTabGlow, "full");
  assert.equal(peek.spaces[0].tiles.length, 2);
  assert.equal(peek.spaces[0].pins.length, 3);
});

function readPage(port, host, path = "/") {
  return new Promise((resolve, reject) => {
    get({ hostname: "127.0.0.1", port, path, headers: { host } }, response => {
      let html = "";
      response.setEncoding("utf8");
      response.on("data", data => { html += data; });
      response.on("error", reject);
      response.on("end", () => resolve({ status: response.statusCode, html }));
    }).on("error", reject);
  });
}

test("the loopback server delivers all workspace destinations with matching SVG icons", async t => {
  const server = await servePages();
  t.after(() => server.close());
  const { port } = server.address();
  const { tabs } = seed({ spaces: Object.values(WORKSPACES) });
  for (const tab of tabs) {
    const host = new URL(tab.url).host;
    const { status, html } = await readPage(port, host);
    assert.equal(status, 200, host);
    assert.ok(html.includes(`<title>${tab.title}</title>`), host);
    assert.ok(html.includes(`href="${tab.favicon}"`), host);
    assert.ok(html.includes("<main>"), host);
    if (tab.id === "kyoto") assert.ok(html.includes('href="http://teahouse.example/"'));
  }
  assert.match((await readPage(port, "teahouse.example")).html, /<h1>Tea House Guide<\/h1>/);
  const tracked = await readPage(port, "teahouse.example", "/?utm_source=demo");
  assert.equal(tracked.status, 200);
  assert.match(tracked.html, /<h1>Tea House Guide<\/h1>/);
  assert.equal((await readPage(port, "teahouse.example", "/missing")).status, 404);
  assert.equal((await readPage(port, "missing.example")).status, 404);
});

const base = { poster: 1, async act() {} };

test("scene settings override chrome and defaults without mutating the workspace", () => {
  const chrome = { ...CHROME_PRESETS.arcSidebar, showProfileDots: false, appearance: "light" };
  assert.equal(seed({ chrome }).settings.appearance, "light");
  assert.equal(seed({ chrome }).settings.showProfileDots, false);
  const settings = { appearance: "dark", showProfileDots: true, tabLayout: "top", bookmarksBar: true };
  const scene = {
    ...base, chrome, settings, spaces: [{ ...WORKSPACES.travel, icon: "plane" }],
    extraTabs: [{ id: "extra", title: "Extra", url: "about:blank", groupId: "g" }],
    extraGroups: [{ id: "g", profileId: "default", windowId: "w1", tabIds: ["extra"] }],
    liveFolders: [{ id: "live" }],
  };
  const result = validateScene("profile-switcher", scene);
  assert.equal(result.profiles.default.icon, "plane");
  assert.equal(result.tabs.at(-1).id, "extra");
  assert.equal(result.windows[0].tabIds.at(-1), "extra");
  assert.deepEqual(result.groups, scene.extraGroups);
  assert.deepEqual(result.liveFolders, scene.liveFolders);
  for (const [key, value] of Object.entries(settings)) assert.equal(result.settings[key], value);
  assert.equal(seed().profiles.default.icon, undefined);
  assert.throws(() => validateScene("other", scene), /profile icon/);
});

test("dry-run checks scene inputs and permits page-free startup", () => {
  const settings = { ...base, skipWaitPage: true, spaces: [{ id: "s", name: "Settings" }] };
  assert.deepEqual(validateScene("settings", settings).tabs, []);
  for (const invalid of [
    { poster: NaN }, { act() {} }, { clipAlt: " " }, { extraArgs: "bad" }, { extraEnv: { ARDIA_DATA_DIR: "/" } },
    { extraTabs: [{ id: "madeira" }] }, { skipWaitPage: false, spaces: settings.spaces },
  ]) assert.throws(() => validateScene("test", { ...base, ...invalid }));
  const files = { "config.json": { open: true }, "fixtures/history": "example" };
  assert.deepEqual(sceneFiles({ extraFiles: files }), files);
  for (const key of ["", "..", "/outside", "dir/../../outside", "dir/../file", "a\\..\\b"]) {
    assert.throws(() => sceneFiles({ extraFiles: { [key]: "x" } }), /scratch file/);
  }
});

test("resume counts only unfinished scenes, including incomplete pairs", t => {
  const dir = mkdtempSync(join(tmpdir(), "feature-selection-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  for (const file of ["b.mp4", "b.webp", "c.webp", "d.mp4"]) writeFileSync(join(dir, file), "x");
  const available = ["c", "e", "a", "b", "d"];
  const batch = selectBatch(["--all", "--out", dir, "--from", "b", "--skip-existing", "--limit", "2"], available);
  assert.deepEqual(batch.skipped.map(item => item.slug), ["b"]);
  assert.deepEqual(batch.pending, ["c", "d"]);
  assert.deepEqual(selectBatch(["d", "c"], available).pending, ["d", "c"]);
  for (const args of [[], ["--all", "a"], ["z"], ["a", "--from", "c"], ["a", "--limit", "0"], ["--all", "--limit", "1.5"]]) {
    assert.throws(() => selectBatch(args, available));
  }
});

test("manifest checkpoints every attempt in sequence and interruption overrides continuation", async t => {
  const dir = mkdtempSync(join(tmpdir(), "feature-report-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const manifest = join(dir, "reports", "clips.json");
  const read = () => JSON.parse(readFileSync(manifest, "utf8")).clips;
  const batch = selectBatch(["--all", "--manifest", manifest, "--continue-on-error"], ["a", "b", "c"]);
  const events = [];
  const film = async slug => {
    events.push(slug);
    await Promise.resolve();
    events.push(slug + "-end");
    if (slug === "b") throw new Error("failed take");
    if (slug === "c") assert.equal(read()[1].error, "failed take");
    return { duration: 4, bytes: 73, posterBytes: 12 };
  };
  const clips = await runBatch(batch, film, () => false);
  assert.deepEqual(read(), clips);
  assert.deepEqual(events, ["a", "a-end", "b", "b-end", "c", "c-end"]);
  assert.deepEqual(clips.map(clip => clip.status), ["pass", "fail", "pass"]);
  let stopped = false;
  await assert.rejects(runBatch(batch, async () => { stopped = true; throw new Error("stop"); }, () => stopped), /stop/);
  assert.equal(read().length, 1);
  batch.values["continue-on-error"] = false;
  await assert.rejects(runBatch(batch, film, () => false), /failed take/);
  assert.equal(read().length, 2);
});

test("dependency checks distinguish the two encoders and report missing tools before recording", () => {
  const ok = name => name === "ffmpeg" ? " V..... libx264rgb encoder\n V..... libx264 encoder" : "";
  preflight(ok);
  for (const missing of ["ffmpeg", "ffprobe", "python3"]) {
    assert.throws(() => preflight(name => {
      if (name === missing) throw new Error("missing " + name);
      return ok(name);
    }), new RegExp("missing " + missing));
  }
  for (const missing of ["libx264", "libx264rgb"]) {
    assert.throws(() => preflight(name => ok(name).replace(missing + " ", "")), new RegExp(missing));
  }
});

test("utility window geometry and pointer events follow the recording target", async () => {
  for (const [captureWindow, window] of [["settings", "settings"], ["little", "w2"]]) {
    const calls = [];
    const ctx = { window: "w2", call(method, params) {
      calls.push({ method, params });
      return { frame: [7, 12, 590, 610] };
    } };
    const args = await targetWindow({ captureWindow }, ctx, "w1");
    assert.deepEqual(args, captureWindow === "settings" ? ["settings"] : ["7", "12", "590", "610"]);
    await ctx.move(20, 32);
    assert.equal(calls.at(-1).method, "input");
    assert.ok(calls.every(call => call.params.window === window));
    assert.equal(ctx.events.length, 1);
  }
  await assert.rejects(targetWindow({ captureWindow: "little" }, { window: "w1" }, "w1"), /window id/);
});

test("clip wiring preserves TypeScript expressions, replaces partial metadata and is idempotent", () => {
  const source = `const x: readonly FeatureItem[] = [
  {
    slug: "one",
    title: docsUrl("test"),
    clip: "old",
  },
  { "slug": "two", "poster": "before" },
  { slug: "untouched", title: "untouched" }
];`;
  const updates = new Map(["one", "two"].map(slug => [slug, { clip: slug + ".mp4", poster: slug + ".webp", clipAlt: 'A "quoted" action' }]));
  const after = wireCategory(source, updates);
  assert.equal(wireCategory(after, updates), after);
  assert.ok(after.includes('title: docsUrl("test")'));
  assert.ok(after.includes('{ slug: "untouched", title: "untouched" }'));
  assert.ok(after.includes('clip: "one.mp4"'));
  assert.ok(after.includes('poster: "one.webp"'));
  assert.ok(after.includes('clipAlt: "A \\"quoted\\" action"'));
  assert.ok(after.includes('"clip": "two.mp4"'));
  assert.ok(after.includes('"poster": "two.webp"'));
  assert.ok(after.includes('"clipAlt": "A \\"quoted\\" action"'));
  assert.ok(!after.includes('"old"') && !after.includes('"before"'));
  assert.throws(() => wireCategory(source, new Map([["missing", {}]])), /Missing literal/);
});

test("publishPair invalidates a partial replacement so resume recaptures it", t => {
  const root = mkdtempSync(join(tmpdir(), "publish-"));
  const out = join(root, "out");
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const first = mkdtempSync(join(root, "init-"));
  writeFileSync(join(first, "demo.mp4"), "old-mp4");
  writeFileSync(join(first, "demo.webp"), "old-webp");
  publishPair(first, out, "demo");
  const nextSrc = mkdtempSync(join(root, "next-"));
  writeFileSync(join(nextSrc, "demo.mp4"), "new-mp4");
  writeFileSync(join(nextSrc, "demo.webp"), "new-webp");
  let renames = 0;
  assert.throws(() => publishPair(nextSrc, out, "demo", {
    copyFileSync,
    rmSync,
    renameSync(from, to) {
      if (++renames === 2) throw new Error("disk full");
      renameSync(from, to);
    },
  }), /disk full/);
  assert.equal(existsSync(join(out, "demo.mp4")), false);
  const resumed = selectBatch(["--all", "--out", out, "--skip-existing"], ["demo"]);
  assert.deepEqual(resumed.pending, ["demo"]);
});

test("overlay escapes apostrophes in scratch paths for ffmpeg sendcmd", t => {
  const root = mkdtempSync(join(tmpdir(), "o'brien-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const [, , , filter] = overlay(root, { pt: [20, 20], hot: [4, 4] }, {
    events: [{ x: 100, y: 100, at: 1000 }], start: 1000, duration: 2, cuts: [],
  }, 1376);
  const expected = join(root, "pointer.txt").replaceAll("'", "'\\\\\\''");
  assert.ok(filter.includes(`sendcmd=f='${expected}'`), filter);
});

test("fixtures, CLI flags and environment additions preserve scratch isolation", () => {
  const scene = {
    ...base, extraFiles: { "nested/history": "history", "config.json": { enabled: true } },
    extraArgs: ["--extra-flag"], extraEnv: { ARDIA_CALENDAR_FIXTURE: "1", ARDIA_LIVE_MOCK: "1" },
  };
  const dir = join(tmpdir(), "example");
  const opts = launchOptions(scene, validateScene("calendar", scene), dir, 8123);
  assert.equal(opts.files["telemetry.json"].sharing, false);
  assert.deepEqual(opts.files["config.json"], { enabled: true });
  assert.equal(opts.files["nested/history"], "history");
  assert.equal(opts.env.HOME, join(dir, "home"));
  assert.equal(opts.env.ARDIA_BACKGROUND, "1");
  assert.equal(opts.env.ARDIA_LIVE_MOCK, "1");
  assert.ok(opts.args.includes("--use-mock-keychain"));
  assert.equal(opts.args.at(-1), "--extra-flag");
});

test("scratch data and raw video are removed after success and each failure stage", async t => {
  const root = mkdtempSync(join(tmpdir(), "take-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  for (const stage of ["start", "record", "encode", "pass"]) {
    let paths;
    const attempt = withTake(root, "scene", async (data, raw) => {
      paths = [data, raw];
      if (stage === "start") throw new Error(stage);
      writeFileSync(raw, "raw");
      if (stage === "record") throw new Error(stage);
      writeFileSync(join(data, "scene.mp4"), "video");
      if (stage === "encode") throw new Error(stage);
      return true;
    });
    if (stage === "pass") assert.equal(await attempt, true);
    else await assert.rejects(attempt, new RegExp(stage));
    assert.ok(paths.every(path => !existsSync(path)));
  }
});
