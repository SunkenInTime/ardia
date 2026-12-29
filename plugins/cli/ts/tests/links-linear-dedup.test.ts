import { describe, expect, test } from "bun:test";
import "./libc-loaded.ts";
import { collectLinksFrom, distinctLinks, readers, wantedUrls } from "../src/browse/read/pages.ts";
import { cleanup, rig } from "./m3/capture-helpers.ts";

describe("linear link deduplication (#217)", () => {
  test("distinctLinks and wantedUrls preserve first-seen order and deduplicate 50,000 URLs", () => {
    const raw = [
      "https://example.test/a#top",
      "https://example.test/b",
      "https://example.test/a#other",
      "https://example.test/c#!/route",
      "https://example.test/c#!/route",
    ];
    expect(distinctLinks(raw)).toEqual([
      "https://example.test/a",
      "https://example.test/b",
      "https://example.test/c#!/route",
    ]);
    expect(wantedUrls({}, ["/b", "/a", "/b"], null, "https://example.test/base")).toEqual([
      "https://example.test/b",
      "https://example.test/a",
    ]);

    const many = Array.from({ length: 50_000 }, (_, i) => `https://example.test/p/${i}#frag`);
    const deduped = distinctLinks([...many, ...many.slice(0, 1_000)]);
    const wanted = wantedUrls({}, many, null);
    expect(deduped).toHaveLength(50_000);
    expect(wanted).toHaveLength(50_000);
    expect(deduped[0]).toBe("https://example.test/p/0");
    expect(deduped[49_999]).toBe("https://example.test/p/49999");
  });

  test("collectLinksFrom deduplicates 40,000 links and picked URLs across listings in first-seen order", async () => {
    const built = rig((method) => {
      if (method === "Target.createTarget") return { targetId: "R1" };
      if (method === "Target.closeTarget") return { success: true };
      return {};
    });
    const prevLinksIn = readers.linksIn;
    const manyA = Array.from({ length: 20_000 }, (_, i) => `https://example.test/item/${i}`);
    const manyB = [
      ...Array.from({ length: 5_000 }, (_, i) => `https://example.test/item/${i}`),
      ...Array.from({ length: 20_000 }, (_, i) => `https://example.test/item/${20_000 + i}`),
    ];
    readers.linksIn = async (_page, listing, _pattern, _timeout, hasNew) => {
      const found = listing.endsWith("/page-1") ? manyA : manyB;
      expect(hasNew?.(found, listing)).toBe(true);
      return found;
    };
    try {
      const [, links, picked, failures] = await collectLinksFrom(
        built.ctx,
        ["https://example.test/page-1", "https://example.test/page-2"],
        "/item/",
        5,
      );
      expect(failures).toEqual([]);
      expect(links).toHaveLength(40_000);
      expect(picked).toHaveLength(40_000);
      expect(picked[0]).toBe("https://example.test/item/0");
      expect(picked[39_999]).toBe("https://example.test/item/39999");
    } finally {
      readers.linksIn = prevLinksIn;
      cleanup();
    }
  });
});
