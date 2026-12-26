import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const read = (path: string) => readFileSync(new URL(path, import.meta.url), "utf8");

test("a demo that starts and stops by how much of it shows never scrolls the page", () => {
  const section = read("../../components/MoreFeatures.astro");
  const names = /\[engineCard[^\]]*\] = \[([^\]]*)\]/.exec(section)?.[1]?.match(/\w+/g) ?? [];
  assert.deepEqual(names, ["engines", "picture", "little"]);
  const cards = { engines: "../../components/EngineSwap.astro", picture: "../../components/features/PictureCard.astro", little: "../../components/features/LittleCard.astro" };
  for (const name of names) {
    const tag = new RegExp(`<\\w+[^>]*\\bdata-${name}\\b[^>]*>`).exec(read(cards[name as keyof typeof cards]))?.[0] ?? "";
    assert.match(tag, /class="[^"]*\bfeature\b/, `${name} is one of the cards below`);
  }
  const rule = /\.features > :global\(\.feature\) \{([^}]*)\}/.exec(section)?.[1] ?? "";
  assert.match(rule, /^\s*overflow-anchor: none;$/m, "otherwise the browser scrolls to hold a moving line still, which starts and stops the demo again");
});
