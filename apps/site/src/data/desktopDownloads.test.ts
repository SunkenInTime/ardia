import assert from "node:assert/strict";
import { globSync, readFileSync } from "node:fs";
import { test } from "node:test";
import { builds, desktopSelection, linuxVersions, selectedBuild } from "./desktopDownloads.ts";
import { DMG, INTEL_DMG, LINUX_ARM_TARBALL, LINUX_TARBALL, NIGHTLY, NIGHTLY_INTEL, WINDOWS_SETUP } from "./release.ts";

test("the hero defaults to the visitor's OS and only offers published architectures", () => {
  for (const [os, cpu, file, nightly] of [
    ["mac", "arm", DMG, NIGHTLY],
    ["windows", undefined, WINDOWS_SETUP.x64, undefined],
    ["windows", "x86", WINDOWS_SETUP.x64, undefined],
    ["windows", "arm", WINDOWS_SETUP.arm64, undefined],
    ["linux", undefined, LINUX_TARBALL, undefined],
    ["linux", "x86", LINUX_TARBALL, undefined],
    ["linux", "arm", LINUX_ARM_TARBALL, undefined],
    ["other", undefined, DMG, NIGHTLY],
  ] as const) {
    const chosen = selectedBuild(desktopSelection(os, cpu));
    assert.equal(chosen.href, file);
    assert.equal(chosen.nightly, nightly);
    assert.ok(chosen.href.includes(chosen.version));
  }
  assert.deepEqual(builds.linux.map(build => build.arch), ["x64", "arm64"]);
  assert.equal(desktopSelection("mac", "arm").indices.linux, 0);
  assert.equal(desktopSelection("windows", "x86").indices.mac, 0);
  assert.equal(desktopSelection("mac", "arm").indices.windows, 0);
});

test("each Linux build is labelled with its own version and channel", () => {
  const { badges, details, summary } = linuxVersions("0.2.54", "0.2.54");
  assert.deepEqual([badges, details, summary], [["v0.2.54"], "x86-64 and Arm64 · Wayland or X11 · 0.2.54", "0.2.54, x86-64 & Arm64"]);
  assert.deepEqual(linuxVersions("0.2.54-nightly.2", "0.2.54-nightly.2").badges, ["Nightly"]);
  for (const [x64, arm64, labels] of [
    ["0.2.54", "0.2.53", ["x64 v0.2.54", "Arm64 v0.2.53"]],
    ["0.2.54-nightly.2", "0.2.53", ["x64 Nightly", "Arm64 v0.2.53"]],
    ["0.2.54", "0.2.54-nightly.2", ["x64 v0.2.54", "Arm64 Nightly"]],
    ["0.2.54-nightly.2", "0.2.54-nightly.1", ["x64 Nightly", "Arm64 Nightly"]],
  ] as const) {
    const differing = linuxVersions(x64, arm64);
    assert.deepEqual(differing.badges, labels);
    assert.equal(differing.details, `x86-64 ${x64} · Arm64 ${arm64} · Wayland or X11`);
    assert.equal(differing.summary, `x86-64 ${x64}, Arm64 ${arm64}`);
  }
});

test("the Linux card and menu never show one processor's version for both", () => {
  const source = (file: string) => readFileSync(new URL(file, import.meta.url), "utf8");
  const card = source("../pages/downloads.astro").match(/data-platform="linux">[\s\S]*?<\/li>/)![0];
  assert.match(card, /\{linux\.badges\.map\(/);
  assert.match(card, /\{linux\.details\}/);
  assert.doesNotMatch(card.replace(/<a[\s\S]*?<\/a>/g, ""), /LINUX_/);
  const menu = source("../components/Header.astro").split("\n").find(line => line.includes("menu-fine bits linux-only"))!;
  const nightly = Array.from(menu.matchAll(/\{(\w+) && <span class="([\w-]+)">Nightly/g), ([, flag, shown]) => [flag, shown]);
  assert.deepEqual(nightly, [["LINUX_NIGHTLY", "x64-only"], ["LINUX_ARM_NIGHTLY", "arm-only"]]);
});

test("a page with a PC download button has one for every system and processor", () => {
  const src = new URL("../", import.meta.url);
  const offers = globSync("**/*.astro", { cwd: src }).flatMap(file => {
    const buttons = readFileSync(new URL(file, src), "utf8").match(/<DownloadButton\b[^>]*>/g) ?? [];
    const platforms = buttons.flatMap(button => button.match(/\bplatform="([^"]*)"/)?.[1] ?? []);
    return platforms.length ? [{ file, platforms: platforms.sort() }] : [];
  });
  assert.ok(offers.some(({ file }) => file.endsWith("cli.astro")));
  for (const { file, platforms } of offers) {
    assert.deepEqual(platforms, ["linux-arm64", "linux-x64", "windows-arm64", "windows-x64"], file);
  }
});

test("Mac visitors without a processor hint can choose either installer before downloading", () => {
  const choice = desktopSelection("mac");
  const options = selectedBuild(choice);
  assert.equal(options.href, "/downloads/#macos");
  assert.equal(options.nightly, options.href);
  assert.equal(options.arch, "");
  choice.indices.mac = 0;
  assert.equal(selectedBuild(choice).href, DMG);
  const intel = selectedBuild(desktopSelection("mac", "x86"));
  assert.equal(intel.href, INTEL_DMG ?? options.href);
  assert.equal(intel.nightly, INTEL_DMG ? NIGHTLY_INTEL : options.href);
  assert.match(readFileSync(new URL("../pages/downloads.astro", import.meta.url), "utf8"), /id="macos"/);
});

test("the top bar navigates to Downloads and the hero falls back to the downloads page", () => {
  const component = (file: string) => readFileSync(new URL("../components/" + file + ".astro", import.meta.url), "utf8");
  const actions = component("Header").split('<div class="actions">')[1].split('id="site-bar-end"')[0];
  assert.match(actions, /class="bar-cta" href=\{pagePath\("downloads"\)\}/);
  assert.doesNotMatch(actions, /data-download|download_clicked|data-send-label/);
  const picker = component("DownloadPicker");
  assert.match(picker, /const downloads = pagePath\("downloads"\)/);
  assert.match(picker, /href=\{downloads\} data-primary/);
  assert.doesNotMatch(picker, /data-frost|backdrop-filter/);
});
