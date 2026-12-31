import assert from "node:assert/strict";
import { CHROME_PRESETS, kitchen, studio, engineering } from "../workspaces.mjs";
import { indigoVelvet } from "../themes.mjs";

const gradient = {
  baseColors: indigoVelvet.stops.map(({ color: { r, g, b } }) => ({ red: r, green: g, blue: b, alpha: 1 })),
  modifiers: { intensityFactor: indigoVelvet.intensity, noiseFactor: indigoVelvet.grain, overlay: indigoVelvet.texture },
  translucencyStyle: "dark",
};
const style = { color: { _0: { blendedGradient: { _0: gradient } } } };
const windowTheme = { background: { single: { _0: { style } } } };
const space = { id: "indigo", title: "Indigo", customInfo: { windowTheme } };

export default {
  spaces: [kitchen, studio, engineering],
  chrome: CHROME_PRESETS.borderless,
  captureWindow: "settings",
  tileCheck: "skip",
  extraEnv: { ARDIA_TEST: "appMenu" },
  extraFiles: {
    "home/Library/Application Support/Arc/StorableSidebar.json": {
      sidebar: { containers: [{ global: {} }, { spaces: [space], items: [] }] },
    },
    "menu.json.pick": space.id,
  },
  durationMin: 4,
  durationMax: 7,
  poster: 3.9,
  clipAlt: "Preview and import opens in the Kitchen profile, then importing applies the Indigo Space’s blue gradient.",
  async setup({ call, sleep }) {
    const { opened } = await call("open_url", { url: "ardia://settings/profiles" });
    assert.equal(opened, true);
    await sleep(650);
    const send = action => call("input", { window: "settings", actions: [action] });
    await send({ type: "click", x: 91, y: 65 });
    await sleep(160);
    await send({ type: "text", text: "Color" });
    await sleep(450);
    await send({ type: "key", key: "enter" });
    await sleep(500);
  },
  async act({ call, move, input, click, sleep, width, height }) {
    const center = Math.round((width + 208) / 2);
    const y = height - 295;
    await move(center - 95, y - 52);
    await move(center, y, 690);
    await input({ type: "click", x: center, y, button: "right" });
    await sleep(600);
    await click(center + 17, height - 182);
    await sleep(720);
    await click(center + 75, height - 103);
    await sleep(850);
    const profile = (await call("profiles.list")).find(row => row.id === kitchen.id);
    assert.equal(profile.theme.intensity, indigoVelvet.intensity);
    assert.equal(profile.theme.grain, indigoVelvet.grain);
    assert.equal(profile.theme.texture, indigoVelvet.texture);
    await move(center - 82, y, 650);
    await sleep(680);
  },
};
