import assert from "node:assert/strict";
import { resolve } from "node:path";
import { CHROME_PRESETS, studio, research, editorial } from "../workspaces.mjs";
import { commandScene } from "./command-bar.mjs";

const extension = resolve(import.meta.dirname, "../../../../../engine/tests/fixtures/ext");

export default commandScene({
  spaces: [studio, research, editorial],
  chrome: CHROME_PRESETS.topToolbar,
  extraArgs: ["--load-extension=" + extension, "--disable-features=DisableLoadExtensionCommandLineSwitch"],
  poster: 3.2,
  clipAlt: "Typing the installed ArdiaCore extension’s name in the Command Bar brings up Open Extension and opens its popup.",
  async setup({ call, instance }) {
    const list = await call("extensions.list", { profile: studio.id });
    const installed = list.find(item => item.enabled && item.name === "ArdiaCore spike extension");
    assert.ok(installed, "The local ArdiaCore extension must be loaded in Studio");
    return { installed, instance };
  },
  async act({ key, type, sleep, installed, instance }) {
    await key("cmd-l", 460);
    await type(installed.name.toLowerCase(), 83);
    await sleep(1050);
    await key("enter", 1350);
    const popup = "chrome-extension://" + installed.id + "/popup.html";
    assert.ok((await instance.targets()).some(target => target.url === popup), popup);
  },
});
