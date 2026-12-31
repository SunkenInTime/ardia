import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { test } from "node:test";

const root = new URL("../", import.meta.url);
const source = (file: string) => readFileSync(new URL(file, root), "utf8");

test("desktop downloads hide the Mac fallback on PCs and offer both Windows and Linux architectures", () => {
  const incomplete: string[] = [];
  const expected = ["linux-arm64", "linux-x64", "mac", "windows-arm64", "windows-x64"];
  const buttonsIn = (file: string) => source(file).match(/<DownloadButton\b[^>]*>/g) ?? [];
  assert.equal(buttonsIn("components/DesktopDownload.astro").length, expected.length, "DesktopDownload must render one button per platform");
  for (const file of readdirSync(root, { recursive: true, encoding: "utf8" })) {
    if (!file.endsWith(".astro") || file === "pages/cli.astro") continue;
    const groups = Map.groupBy(buttonsIn(file), button => button.match(/\blocation=(\S+)/)?.[1]);
    for (const [location, group] of groups) {
      const platforms = group.map(button => button.match(/\bplatform="([^"]+)"/)?.[1] ?? "mac");
      const mac = group[platforms.indexOf("mac")];
      if (!mac?.includes("not-pc") || platforms.sort().join() !== expected.join()) {
        incomplete.push(`${file} at ${location}`);
      }
    }
  }
  assert.deepEqual(incomplete, []);
});

test("the demo band is visible on PCs independently of the Mac experiment", () => {
  assert.match(source("components/Showcase.astro"), /if \(band && document\.documentElement\.dataset\.pc\)\s*\{\s*band\.hidden = false;/);
});
