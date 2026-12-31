import { CHROME_PRESETS, engineering, studio, travel } from "../workspaces.mjs";
import { changeSettings, openPane, settingsScene } from "./automatic-pip.mjs";

export default settingsScene({
  spaces: [engineering, studio, travel],
  chrome: CHROME_PRESETS.rightSidebar,
  settings: { videoUpscaling: false },
  poster: 3.6,
  clipAlt: "Tabs settings opens to Media, where Video upscaling turns on for low-resolution video on Apple silicon.",
  async act({ call, move, sleep, width, height }) {
    await move(width - 180, height - 225);
    await sleep(440);
    await move(346, 140, 680);
    await openPane(call, "media");
    await sleep(870);
    await move(width - 54, 286, 720);
    await sleep(330);
    await changeSettings(call, { videoUpscaling: true });
    await sleep(880);
    await move(width - 240, height - 168, 620);
    await sleep(580);
  },
});
