import { expect, test } from "bun:test";
import { interactiveListed, type Row } from "../src/browse/snapshot/render.ts";
import { Node } from "../src/browse/snapshot/tree.ts";

test("a long enabled list checks disabled state a bounded number of times per item", () => {
  let checks = 0;
  class Properties extends Map<string | null, unknown> {
    override get(key: string | null) {
      if (key === "disabled") checks++;
      return super.get(key);
    }
  }
  const rows = Array.from({ length: 500 }, (_, i): Row => [0, new Node("option", String(i), "", new Properties())]);
  expect(interactiveListed(rows, false)).toHaveLength(rows.length);
  expect(checks).toBeLessThan(10 * rows.length);
});

test("an unfolded parent run preserves nested and subsequent disabled groups", () => {
  const options = (level: number) => Array.from({ length: 6 }, (_, i): Row =>
    [level, new Node("option", String(i), "", new Map([["disabled", i < 3]]))]);
  const rows: Row[] = [[0, new Node("option", "A")], ...options(1), [0, new Node("option", "B")],
    [0, new Node("button", "Reset")], ...options(0)];
  const lines = interactiveListed(rows, false).map((item) => item.text);
  expect(lines.filter((line) => line.includes("3 disabled options"))).toHaveLength(2);
  expect(lines).toHaveLength(11);
});
