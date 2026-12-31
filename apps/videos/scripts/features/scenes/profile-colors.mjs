import assert from "node:assert/strict";
import { indigoVelvet, mossOchre } from "../themes.mjs";
import { CHROME_PRESETS, studio, music, research } from "../workspaces.mjs";

export default {
  spaces: [studio, music, research],
  chrome: CHROME_PRESETS.softGlow,
  tileCheck: "skip",
  durationMin: 4,
  durationMax: 7,
  poster: 3.1,
  clipAlt: "The Studio sidebar shifts from teal denim to indigo sand and a three-color ochre gradient, then back to teal.",
  async act({ call, sleep, move, height, sidebar }) {
    await move(sidebar + 44, height - 118);
    await sleep(750);
    for (const theme of [indigoVelvet, mossOchre, studio.theme]) {
      const { theme: shown } = await call("profiles.setLook", { profile: studio.id, theme });
      assert.equal(shown.texture, theme.texture);
      assert.equal(shown.grain, theme.grain);
      assert.equal(shown.angle, theme.angle);
      assert.equal(shown.stops.length, theme.stops.length);
      await sleep(1460);
    }
  },
};
