import assert from "node:assert/strict";
import { CHROME_PRESETS, engineering, research, product } from "../workspaces.mjs";
import { url } from "../seed.mjs";
import { folderFiles } from "./live-folders.mjs";

const folder = "reviews";
const changes = ["Cache API responses", "Unify event labels", "Add retry limits", "Trace cold starts", "Update schema", "Index project IDs"];
const items = changes.map((title, i) => ({
  id: "review-" + i, source: "github", title, url: url(engineering.pages[i % engineering.pages.length].key) + "#" + i,
  pr: { number: 104 - i, repo: i < 4 ? "studio/core" : "studio/data", author: "studio", draft: i % 2 === 1 },
}));

export default {
  spaces: [{ ...engineering, folder: undefined }, research, product],
  chrome: CHROME_PRESETS.borderless,
  extraFiles: folderFiles(engineering, { id: folder, name: "Pull Requests", kind: "pullRequests", sources: ["github"] }, items),
  tileCheck: "skip",
  durationMin: 4,
  durationMax: 7,
  poster: 3.45,
  minMotion: 0.5,
  clipAlt: "The Pull Requests folder narrows to ready reviews, then to changes in the core repository.",
  async act({ call, move, sleep, sidebar }) {
    const checkListed = async expected => {
      const { items } = await call("live.items", { folder });
      const listed = items.filter(row => row.shown === "listed").map(row => row.item.id);
      assert.deepEqual(listed.sort(), expected.map(item => item.id).sort());
    };
    await checkListed(items);
    await move(sidebar + 148, 370);
    await sleep(500);
    await move(104, 207, 590);
    const ready = items.filter(item => !item.pr.draft);
    const core = ready.filter(item => item.pr.repo === "studio/core");
    for (const [query, expected] of [["draft:false", ready], ["draft:false repo:studio/core", core]]) {
      const changed = await call("live.update", { folder, query });
      assert.equal(changed.query, query);
      await sleep(780);
      await checkListed(expected);
      await move(112, 207 + 30 * expected.length, 460);
    }
    await move(sidebar + 148, 370, 560);
    await sleep(940);
  },
};
