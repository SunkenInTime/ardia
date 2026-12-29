import assert from "node:assert/strict";
import { test } from "node:test";
import { files, production, read } from "../../../scripts/lib/gpui-source.mjs";

const readsText = (code) => /\bitems\s*\.\s*text(?:\(\)|\b)/.test(code);

test("the bookmarks bar takes a name from a drag only through name_of_only_link, which counts every link in it (#18878)", () => {
  const bar = files("crates/ui/src/bookmarks_bar", (path) => path.endsWith(".rs")).map((path) => [path, production(read(path))]);
  assert.deepEqual(bar.filter(([, code]) => readsText(code)).map(([path]) => path), [], "the text may belong to a link that isn't kept");
  assert.equal(bar.filter(([, code]) => /\bname_of_only_link\(items\)/.test(code)).length, 1);
  assert.ok(readsText("let text = items\n        .text().filter(|_| usable.len() == 1);"));
});
