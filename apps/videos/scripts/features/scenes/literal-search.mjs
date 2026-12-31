import assert from "node:assert/strict";
import { CHROME_PRESETS, engineering, research, kitchen } from "../workspaces.mjs";
import { url } from "../seed.mjs";
import { commandScene } from "./command-bar.mjs";

const reference = url("core");
const query = "api.core.example";

export default commandScene({
  spaces: [engineering, research, kitchen],
  chrome: CHROME_PRESETS.compactBar,
  settings: { searchEngine: "custom", customSearchUrl: reference + "#search=%s:~:text=%s" },
  poster: 2.95,
  clipAlt: "Shift, Command and Return search the local API reference for api.core.example instead of opening the host.",
  async act({ key, type, sleep, active }) {
    await key("cmd-l", 490);
    await type(query, 99);
    await sleep(1020);
    await key("cmd-shift-enter", 1420);
    const result = await active();
    assert.equal(result.id, "core");
    assert.ok(result.url.startsWith(reference + "#search=" + query), result.url);
    assert.equal(result.title, "Core API Docs");
  },
});
