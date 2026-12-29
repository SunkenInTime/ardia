import assert from "node:assert/strict";
import { test } from "node:test";
import { read } from "../../../scripts/lib/gpui-source.mjs";

const patch = "engine/patches/chromium-linux-hosted-browser-windows.patch";

test("Chromium registers none of its reserved shortcuts with a modifier in a window Ardia hosts on Linux (#13684)", () => {
  const added = read(patch).split("\n").filter((line) => line.startsWith("+")).map((line) => line.slice(1)).join("\n");
  assert.match(added, /if \(g_ardia_linux_hosts_normal_windows && GetIsNormalType\(\) &&\s+entry\.modifiers != ui::EF_NONE && IsReservedCommand\(entry\.command_id\)\) \{\s+continue;/, "or Ctrl+T opens a tab whatever it is set to, and the page never gets it");
  const series = read("engine/patches/series").split("\n").find((line) => line.includes("chromium-linux-hosted-browser-windows.patch"));
  assert.match(series, /\blinux$/, "Windows switches all of Chromium's shortcuts off with a patch of its own");
});
