import { expect, test } from "bun:test";
import { TOUCH_PROBE } from "../../src/browse/act/pointer.ts";

test("the touch probe follows the current touch points even when the document's handler properties are stale", () => {
  const probe = new Function("navigator", "window", `return (${TOUCH_PROBE})()`);
  for (const window of [{}, { ontouchstart: null }]) {
    expect(probe({ maxTouchPoints: 0 }, window)).toBe(false);
    expect(probe({ maxTouchPoints: 1 }, window)).toBe(true);
  }
});
