import { afterEach, describe, expect, test } from "bun:test";
import "./libc-loaded.ts";
import { settledSuggestions, SUGGESTION_SETTLE } from "../src/browse/act/fields.ts";
import { Element } from "../src/browse/state/page.ts";
import { cleanup, rig } from "./m3/capture-helpers.ts";

afterEach(cleanup);

describe("Wave 25: precise settledSuggestions wakeup", () => {
  test("wakes reliably right after SUGGESTION_SETTLE without early-wake extra polls across repeated runs", async () => {
    for (let round = 0; round < 10; round += 1) {
      let virtualSec = 10;
      const sleeps: number[] = [];
      const clock = {
        now: () => virtualSec,
        sleep: async (seconds: number) => {
          sleeps.push(seconds);
          virtualSec += seconds;
        },
      };
      const changedAt = virtualSec * 1000 - (SUGGESTION_SETTLE * 1000 - 25);
      let polls = 0;
      const { ctx } = rig((method, params) => {
        if (method === "Runtime.callFunctionOn") {
          const fn = String(params["functionDeclaration"] ?? "");
          if (fn.includes("suggestionState")) {
            polls += 1;
            return { result: { value: { busy: false, changed: changedAt, since: changedAt - 10, now: virtualSec * 1000 } } };
          }
          if (fn.includes("suggestions(")) return { result: { type: "object", objectId: "OBJ-OPTS" } };
          return { result: { value: [{ text: "Books" }] } };
        }
        if (method === "Runtime.getProperties") return { result: [{ name: "0", value: { objectId: "OBJ-OPT-0" } }] };
        if (method === "DOM.describeNode") return { node: { backendNodeId: 77, nodeName: "LI" } };
        return undefined;
      });
      const page = await ctx.state.page();
      const el = new Element(page.mainFrame ?? "MAIN", "OBJ-COMBO", 55, "combobox");

      const [, , fresh] = await settledSuggestions(page, el, 1.0, "Books", clock);
      expect(fresh).toBe(true);
      expect(polls).toBe(2);
      expect(sleeps).toHaveLength(1);
      expect(sleeps[0]).toBeCloseTo(0.028, 6);
      cleanup();
    }
  });

  test("keeps 100 ms polling while busy even near settle boundary and clamps sleep to the remaining deadline", async () => {
    let virtualSec = 10;
    const sleeps: number[] = [];
    const pollTimes: number[] = [];
    const clock = {
      now: () => virtualSec,
      sleep: async (seconds: number) => {
        sleeps.push(seconds);
        virtualSec += seconds;
      },
    };
    const changedAt = virtualSec * 1000 - (SUGGESTION_SETTLE * 1000 - 25);
    const { ctx } = rig((method, params) => {
      if (method === "Runtime.callFunctionOn") {
        const fn = String(params["functionDeclaration"] ?? "");
        if (fn.includes("suggestionState")) {
          pollTimes.push(virtualSec * 1000);
          return { result: { value: { busy: true, changed: changedAt, since: changedAt - 10, now: virtualSec * 1000 } } };
        }
        if (fn.includes("suggestions(")) return { result: { type: "object", objectId: "OBJ-OPTS" } };
        return { result: { value: [] } };
      }
      if (method === "Runtime.getProperties") return { result: [] };
      return undefined;
    });
    const page = await ctx.state.page();
    const el = new Element(page.mainFrame ?? "MAIN", "OBJ-COMBO", 56, "combobox");

    const [, , fresh] = await settledSuggestions(page, el, 0.14, "Books", clock);
    expect(fresh).toBe(false);
    expect(pollTimes).toHaveLength(3);
    expect(sleeps).toHaveLength(2);
    expect(sleeps[0]).toBeCloseTo(0.1, 6);
    expect(sleeps[1]).toBeCloseTo(0.04, 6);
    expect((pollTimes[1] as number) - (pollTimes[0] as number)).toBeCloseTo(100, 6);
    expect((pollTimes[2] as number) - (pollTimes[0] as number)).toBeCloseTo(140, 6);
  });
});
