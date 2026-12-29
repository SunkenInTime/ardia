import assert from "node:assert/strict";
import { test } from "node:test";
import { functionBody, maskLiterals, production, read } from "../../../scripts/lib/gpui-source.mjs";

test("Windows reads and writes a plugin's version only through version_file (#17600)", () => {
  const code = maskLiterals(production(read("crates/app/src/plugins/os_fs/windows.rs")));
  assert.match(functionBody(code, "read"), /\bread_whole\s*\(/, "a read that isn't finished is tried again");
  const swap = functionBody(code, "swap");
  assert.match(swap, /let text = text_of\(target\);/, "every version file has the same length");
  assert.equal(swap.match(/\btext\.as_bytes\(\)/g)?.length, 2, "both ways to publish write that text");
});
