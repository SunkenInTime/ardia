import assert from "node:assert/strict";
import { test } from "node:test";
import { app, functionBody, production, read } from "../../../scripts/lib/gpui-source.mjs";

test("Windows reads accessibility settings on launch and again on system broadcasts", () => {
  const platform = production(read(`${app}/platform/mod.rs`));
  assert.match(platform, /cfg_attr\(windows, path = "\.\.\/system_contrast\/windows\.rs"\)/);
  const adapter = production(read(`${app}/system_contrast/windows.rs`));
  const settings = functionBody(adapter, "read");
  for (const setting of ["SPI_GETHIGHCONTRAST", "SPI_GETCLIENTAREAANIMATION", "EnableTransparency"]) {
    assert.ok(settings.includes(setting), setting);
  }
  const observe = functionBody(adapter, "observe");
  const [startup, changed] = observe.split("cx.on_system_settings_changed(");
  assert.match(startup, /\.read\(\)/);
  assert.match(changed, /\.read\(\)/);
  assert.match(changed, /ShellEffect::DisplayOptions/);
  assert.match(changed, /ShellEffect::SystemReduceMotion/);
  const host = production(read("third_party/gpui/gpui_windows/src/platform.rs"));
  const messages = functionBody(host, "handle_msg");
  for (const message of ["WM_SETTINGCHANGE", "WM_THEMECHANGED", "WM_SYSCOLORCHANGE"]) {
    assert.ok(messages.includes(message), message);
  }
});
