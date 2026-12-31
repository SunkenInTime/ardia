import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import release from "./release.json" with { type: "json" };
import { DMG, INTEL_DMG, LINUX_ARM_TARBALL, LINUX_TARBALL, NIGHTLY, NIGHTLY_INTEL, WINDOWS_SETUP } from "./release.ts";

const downloads = "https://github.com/ardia-browser/ardia/releases/download";

test("Windows links use the published GPUI installer for each architecture", () => {
  const source = readFileSync(new URL("./release.ts", import.meta.url), "utf8");
  assert.doesNotMatch(source, /windows-alpha|Ardia-Setup-/i);
  const { windows } = release;
  assert.match(windows, /^\d+\.\d+\.\d+(-nightly\.\d+)?$/);
  for (const arch of ["x64", "arm64"] as const) {
    assert.equal(WINDOWS_SETUP[arch], `${downloads}/v${windows}/Ardia-${windows}-windows-${arch}-setup.exe`);
  }
});

test("Linux and stable Mac downloads use independent pins and Mac nightlies keep rolling", () => {
  const { version, intel, linux, linuxArm64 } = release;
  assert.equal(LINUX_TARBALL, `${downloads}/v${linux}/Ardia-${linux}-linux-x64.tar.xz`);
  assert.equal(LINUX_ARM_TARBALL, `${downloads}/v${linuxArm64}/Ardia-${linuxArm64}-linux-arm64.tar.xz`);
  assert.equal(DMG, `${downloads}/v${version}/Ardia-${version}.dmg`);
  assert.equal(INTEL_DMG, `${downloads}/v${intel}/Ardia-${intel}-x86_64.dmg`);
  assert.deepEqual([NIGHTLY, NIGHTLY_INTEL], ["/nightly", "/nightly-intel"]);
});

test("the short Linux links open Downloads and the RPM repository serves ARM64 its published package", () => {
  const nginx = readFileSync(new URL("../../../../infra/site/nginx.conf", import.meta.url), "utf8");
  for (const path of ["/linux", "/linux/", "/download", "/download/"]) assert.ok(nginx.includes(`location = ${path} { return 301 /downloads/; }`), path);
  const routes = Array.from(nginx.matchAll(/location ~ "([^"]+)" \{([^}]*)\}/g), ([, pattern, body]) => ({ pattern: new RegExp(pattern), body }));
  const { linuxArm64 } = release;
  const file = `Ardia-${linuxArm64}-linux-arm64.rpm`;
  const matches = routes.map(({ pattern, body }) => ({ groups: pattern.exec(`/rpm/stable/aarch64/${file}`)?.groups, body })).filter(({ groups }) => groups);
  assert.equal(matches.length, 1);
  const [{ groups, body }] = matches;
  const target = body.match(/return 302 (\S+);/)![1].replace(/\$(\w+)/g, (_, name) => groups![name]);
  assert.equal(target, `${downloads}/v${linuxArm64}/${file}`);
});
