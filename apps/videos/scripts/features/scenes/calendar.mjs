import assert from "node:assert/strict";
import { CHROME_PRESETS, studio, music, editorial } from "../workspaces.mjs";
import { settingsFrame, settingsScene } from "./keyboard-shortcuts.mjs";

export default settingsScene({
  spaces: [studio, music, editorial],
  chrome: CHROME_PRESETS.borderless,
  pane: "general",
  extraEnv: { ARDIA_CALENDAR_FIXTURE: "1" },
  extraFiles: {
    "calendar-fixture.json": {
      calendars: [{ id: "studio", title: "Studio", color: "#1A73E8", account: "Studio", accountType: "calDAV", owned: true }],
      events: [],
    },
  },
  poster: 4.8,
  clipAlt: "Searching Settings for countdown reveals the lead times for the next meeting badge.",
  async act({ call, search, width, click, sleep, key }) {
    await search("countdown");
    const before = await settingsFrame(call);
    await click(width - 117, 310);
    await sleep(1380);
    assert.ok(await settingsFrame(call) > before, "No redraw after opening the countdown menu");
    await key("escape");
    await sleep(670);
  },
});
