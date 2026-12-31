import assert from "node:assert/strict";
import { CHROME_PRESETS, travel, kitchen, studio } from "../workspaces.mjs";
import { url } from "../seed.mjs";
import { commandScene, warmTabs } from "./command-bar.mjs";

const completed = "https://www.example.com/";

export default commandScene({
  spaces: [travel, kitchen, studio],
  chrome: CHROME_PRESETS.topToolbar,
  settings: { showFullUrl: true },
  poster: 3.85,
  clipAlt: "Control and Return expand the single word example into www.example.com and load the local Coastal Walks guide.",
  async setup(ctx) {
    await warmTabs(ctx, "trails", "madeira");
    const source = await ctx.instance.page(url("trails"));
    try {
      const html = await source.eval("document.documentElement.outerHTML");
      assert.ok(html.includes("Coastal walks"));
      return { instance: ctx.instance, body: Buffer.from("<!doctype html>" + html).toString("base64") };
    } finally {
      source.close();
    }
  },
  async act({ key, type, sleep, active, instance, body }) {
    const page = await instance.page(url("madeira"));
    try {
      await page.send("Fetch.enable", { patterns: [{ urlPattern: completed, resourceType: "Document" }] });
      let supplied;
      page.on("Fetch.requestPaused", ({ requestId, request }) => {
        supplied = page.send("Fetch.fulfillRequest", {
          requestId, responseCode: 200, body,
          responseHeaders: [{ name: "Content-Type", value: "text/html; charset=utf-8" }],
        }).then(() => request.url, error => error);
      });
      await key("cmd-l", 520);
      await type("example", 152);
      await sleep(1050);
      await key("ctrl-enter", 1660);
      assert.equal((await active()).url, completed);
      assert.equal(await supplied, completed);
      assert.equal(await page.eval("document.title"), "Coastal Walks");
    } finally {
      page.close();
    }
  },
});
