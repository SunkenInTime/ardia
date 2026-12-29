import assert from "node:assert/strict";
import { test } from "node:test";
import { app, read } from "../../../scripts/lib/gpui-source.mjs";

test("Settings checks the browser registration written by the Windows installer (#13611)", () => {
  const installer = read("packaging/windows/installer/Ardia.iss").split(/\r?\n/);
  const values = JSON.parse(read(`${app}/system_probe/windows_browser_registration.json`));
  for (const [key, name, value] of values) {
    const data = value.replaceAll('"', '""');
    const row = `Root: HKCU; Subkey: "${key}"; ValueType: string; ValueName: "${name}"; ValueData: "${data}"`;
    assert.ok(installer.some((line) => line === row || line.startsWith(`${row};`)), row);
  }
});
