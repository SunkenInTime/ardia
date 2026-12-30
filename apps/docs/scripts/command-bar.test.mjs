import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

test("the command bar guide reserves Control+N and Control+P suggestion navigation for Mac", () => {
  const guide = readFileSync(new URL("../docs/command-bar.mdx", import.meta.url), "utf8").replaceAll(/<\/?kbd>/g, "");
  const keys = guide.split(/\r?\n/)
    .filter((line) => line.startsWith("|") && /suggestion/i.test(line))
    .map((row) => row.split("|")[1]);

  assert.ok(keys.some((key) => key.includes("↑") && key.includes("↓")));
  const shared = keys.filter((key) => !/Mac only/i.test(key));
  assert.doesNotMatch(shared.join(" "), /(?:Ctrl\+|⌃)[NP]\b/i);
});
