import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { runInNewContext } from "node:vm";
import { desktopSelection, selectedBuild } from "../data/desktopDownloads.ts";
import { LINUX_ARM_TARBALL, LINUX_TARBALL, WINDOWS_SETUP } from "../data/release.ts";

const source = readFileSync(new URL("../components/Device.astro", import.meta.url), "utf8").match(/<script is:inline>([\s\S]*)<\/script>/)![1];
const chromium = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/145.0.0.0 Safari/537.36";
const firefox = (cpu: string) => `Mozilla/5.0 (X11; Linux ${cpu}; rv:147.0) Gecko/20100101 Firefox/147.0`;

interface Visitor { userAgent: string; platform?: string; architecture?: string; refuses?: boolean; search?: string }

async function offered({ userAgent, platform = "", architecture, refuses, search = "" }: Visitor) {
  const dataset: Record<string, string> = {};
  const hints = refuses ? () => Promise.reject(new Error("NotAllowedError")) : () => Promise.resolve({ architecture });
  const userAgentData = architecture !== undefined || refuses ? { mobile: false, getHighEntropyValues: hints } : undefined;
  runInNewContext(source, {
    document: { documentElement: { dataset } },
    navigator: { userAgent, platform, maxTouchPoints: 0, userAgentData },
    location: { hostname: search ? "localhost" : "ardia.dev", search },
    matchMedia: () => ({ matches: false }),
    URLSearchParams,
  });
  await new Promise(setImmediate);
  return { ...dataset, href: selectedBuild(desktopSelection(dataset.os, dataset.arch)).href };
}

test("an Arm64 Linux visitor is offered the Arm64 build from any hint the browser gives", async () => {
  for (const visitor of [
    { userAgent: chromium, platform: "Linux x86_64", architecture: "arm" },
    { userAgent: firefox("aarch64"), platform: "Linux aarch64" },
    { userAgent: firefox("x86_64"), platform: "Linux aarch64" },
    { userAgent: chromium, search: "?nnos=linux&nnarch=arm" },
  ]) {
    const { os, arch, href } = await offered(visitor) as Record<string, string>;
    assert.deepEqual({ os, arch, href }, { os: "linux", arch: "arm", href: LINUX_ARM_TARBALL }, JSON.stringify(visitor));
  }
});

test("a Linux visitor whose processor is x86 or unknown is offered x64", async () => {
  for (const visitor of [
    { userAgent: chromium, platform: "Linux x86_64", architecture: "x86" },
    { userAgent: chromium, platform: "Linux x86_64", architecture: "" },
    { userAgent: chromium, platform: "Linux x86_64", refuses: true },
    { userAgent: firefox("x86_64"), platform: "Linux x86_64" },
    { userAgent: firefox("armv7l"), platform: "Linux armv7l" },
  ]) assert.equal((await offered(visitor)).href, LINUX_TARBALL, JSON.stringify(visitor));
});

test("the Linux check leaves Windows and Android visitors alone", async () => {
  const windows = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/145.0.0.0 Safari/537.36";
  assert.equal((await offered({ userAgent: windows, platform: "Win32", architecture: "arm" })).href, WINDOWS_SETUP.arm64);
  const phone = await offered({ userAgent: "Mozilla/5.0 (Linux; Android 16; Pixel 10) Mobile", platform: "Linux aarch64" }) as Record<string, string>;
  assert.deepEqual([phone.os, phone.device, phone.arch], ["android", "phone", undefined]);
});
