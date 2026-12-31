import assert from "node:assert/strict";
import { CHROME_PRESETS, kitchen, music, research } from "../workspaces.mjs";
import { url } from "../seed.mjs";

const instructions = [
  ["Mix", "Stir the flour and water until no dry patches remain. Cover the bowl and let it rest while you weigh the starter and salt."],
  ["Fold", "With wet hands, lift one edge of the dough and fold it over the center. Turn the bowl a quarter turn and repeat on each side."],
  ["Shape", "Turn the dough onto a lightly floured counter. Draw the edges underneath to make a smooth ball and rest it seam side up in a lined basket."],
  ["Bake", "Tip the loaf onto parchment, score a single long cut and lower it into the hot pot. Remove the lid halfway through to brown the crust."],
];

export default {
  spaces: [kitchen, music, research],
  chrome: CHROME_PRESETS.topToolbar,
  tileCheck: "skip",
  durationMin: 4,
  durationMax: 7,
  poster: 2.4,
  clipAlt: "Scrolling down a sourdough recipe shrinks the toolbar to a strip. Scrolling back up restores the address and buttons.",
  async setup({ page, instance, call }) {
    const { values } = await call("settings.set", { values: { hideToolbarWhileScrolling: true } });
    assert.equal(values.hideToolbarWhileScrolling, true);
    const [original, range] = await page.eval(`(() => {
      const main = document.querySelector("main");
      for (const [name, text] of ${JSON.stringify(instructions)}) {
        const heading = document.createElement("h2");
        heading.textContent = name;
        const p = document.createElement("p");
        p.textContent = text;
        main.append(heading, p);
      }
      return [innerHeight, document.scrollingElement.scrollHeight - innerHeight];
    })()`);
    assert.ok(range > 320);
    return { original, instance };
  },
  async act({ instance, input, move, sleep, width, height, original }) {
    const page = await instance.page(url("bread"));
    const x = width - 230, y = Math.round(height * 0.64);
    const scroll = async direction => {
      const wheel = (dy, phase) => input({ type: "scroll", x, y, native: true, dy, phase });
      for (let i = 0; i < 24; i++) {
        await wheel(direction * Math.round(32 * Math.sin((i + 1) * Math.PI / 25)), i ? "changed" : "began");
        await sleep(29);
      }
      await wheel(0, "ended");
      await sleep(660);
    };
    try {
      await move(x, y);
      await sleep(890);
      await scroll(-1);
      const [offset, expanded] = await page.eval("[scrollY, innerHeight]");
      assert.ok(offset > 150 && expanded > original, JSON.stringify({ offset, expanded, original }));
      await sleep(820);
      await scroll(1);
      assert.ok(await page.eval("scrollY") < offset);
      assert.equal(await page.eval("innerHeight"), original);
      await sleep(810);
    } finally {
      page.close();
    }
  },
};
