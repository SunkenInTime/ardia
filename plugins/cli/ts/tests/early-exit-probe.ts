import assert from "node:assert/strict";
import { beforeAll, describe, test } from "bun:test";
import { cases, outcomeOf } from "./early-exit-cases.ts";

const [, shortRun, expected] = cases[0] as (typeof cases)[number];

if (process.env["EARLY_EXIT_HOOK"] === "1") {
  let inHook = "";
  beforeAll(async () => {
    inHook = await outcomeOf(shortRun);
  }, 20_000);
  test("the file's beforeAll", () => assert.equal(inHook, expected));
}

for (const [name, work, wanted] of cases) test(name, async () => assert.equal(await outcomeOf(work), wanted), 20_000);

describe("a group", () => {
  let inHook = "";
  beforeAll(async () => {
    inHook = await outcomeOf(shortRun);
  }, 20_000);
  test("the group's beforeAll", () => assert.equal(inHook, expected));
});
