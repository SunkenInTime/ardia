import assert from "node:assert/strict";
import { CHROME_PRESETS, music, kitchen, travel } from "../workspaces.mjs";

export default {
  spaces: [music, kitchen, travel],
  chrome: CHROME_PRESETS.rightSidebar,
  tileCheck: "skip",
  minMotion: 1.0,
  poster: 3.8,
  clipAlt: "Sort Tabs by Title moves Live Sessions above Synth Patchbook and Vinyl Index while the pins stay put.",
  async act({ call, input, move, sleep, window, width, sidebar }) {
    const rows = () => call("tabs.list", { window, profile: music.id });
    const before = await rows();
    await move(width - sidebar - 146, 390);
    await sleep(590);
    await input({ type: "key", key: "cmd-l" });
    await sleep(380);
    for (const text of ["Sort ", "Tabs ", "by ", "Title"]) {
      await input({ type: "text", text });
      await sleep(300);
    }
    await sleep(670);
    await input({ type: "key", key: "enter" });
    await move(width - sidebar - 70, 332, 620);
    await sleep(940);
    const after = await rows();
    const order = list => list.filter(row => !row.pinned).map(row => row.id);
    assert.notDeepEqual(order(after), order(before));
    assert.deepEqual(order(after), ["liner", "live", "patches", "vinyl"]);
    const pins = list => list.filter(row => row.pinned).map(row => row.id);
    assert.deepEqual(pins(after), pins(before));
    await sleep(790);
  },
};
