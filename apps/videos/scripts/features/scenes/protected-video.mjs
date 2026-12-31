import { CHROME_PRESETS, kitchen, product, music } from "../workspaces.mjs";
import { changeSettings, openPane, settingsScene } from "./automatic-pip.mjs";

export default settingsScene({
  spaces: [kitchen, product, music],
  chrome: CHROME_PRESETS.softGlow,
  pane: "advanced",
  settings: { engineMode: "automatic", protectedVideoInWebKit: false },
  poster: 3.7,
  clipAlt: "The Web engine pane opens in Advanced settings. Adding streaming sites creates a WebKit rule for protected video.",
  async act({ call, move, sleep, width, height }) {
    await move(width - 180, height - 158);
    await sleep(420);
    await move(342, 97, 730);
    await openPane(call, "webEngine");
    await sleep(910);
    await move(width - 202, 166, 670);
    await sleep(380);
    await changeSettings(call, { protectedVideoInWebKit: true });
    await sleep(660);
    await move(width - 90, 222, 550);
    await sleep(980);
  },
});
