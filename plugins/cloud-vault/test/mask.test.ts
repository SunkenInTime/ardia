import assert from "node:assert/strict";
import { test } from "node:test";

import { BULLET, maskedEdit } from "../src/mask.ts";

const dots = (count: number) => BULLET.repeat(count);

test("maskedEdit preserves trailing characters on middle inserts, replacements, prepends, appends and backspaces", () => {
  assert.equal(maskedEdit("abcdef", `${dots(2)}X${dots(4)}`), "abXcdef");
  assert.equal(maskedEdit("abcdef", `${dots(2)}XY${dots(2)}`), "abXYef");
  assert.equal(maskedEdit("abcdef", `Z${dots(6)}`), "Zabcdef");
  assert.equal(maskedEdit("abcdef", `${dots(6)}Z`), "abcdefZ");
  assert.equal(maskedEdit("abcdef", dots(4)), "abcd");
  assert.equal(maskedEdit("abcdef", ""), "");
  assert.equal(maskedEdit("abcdef", "newpass"), "newpass");
  assert.equal(maskedEdit("ab", `${dots(2)}X${dots(2)}`), "abX");
});
