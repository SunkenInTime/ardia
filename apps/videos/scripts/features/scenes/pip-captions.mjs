import { CHROME_PRESETS, research, kitchen, travel } from "../workspaces.mjs";
import { changeSettings, openPane, settingsScene } from "./automatic-pip.mjs";

export default settingsScene({
  spaces: [research, kitchen, travel],
  chrome: CHROME_PRESETS.topToolbar,
  settings: { pipCaptionSize: 90, pipCaptionWeight: "regular", pipCaptionPosition: "bottom" },
  poster: 4.8,
  clipAlt: "The live caption preview grows larger and bolder, then moves the subtitles from the bottom to the top of the picture.",
  async act({ call, move, sleep, width, height }) {
    await move(310, 180);
    await sleep(480);
    await openPane(call, "captions");
    await sleep(950);
    await move(width - 165, height - 225, 530);
    for (const pipCaptionSize of [100, 110, 120, 130]) {
      await changeSettings(call, { pipCaptionSize });
      await sleep(110);
    }
    await move(width - 75, height - 143, 540);
    await changeSettings(call, { pipCaptionWeight: "bold" });
    await sleep(700);
    await move(width - 142, height - 100, 510);
    await changeSettings(call, { pipCaptionPosition: "top" });
    await sleep(1040);
    await move(348, height - 130, 590);
    await sleep(430);
  },
});
