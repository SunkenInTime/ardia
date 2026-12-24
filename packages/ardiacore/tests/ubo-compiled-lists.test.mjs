import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

import { OfflineError, patchedUblock } from "../../../scripts/lib/ublock-pinned.mjs";

const UBO_SCRIPT = new URL("../../../crates/ardia-app/resources/ubo.sh", import.meta.url);
const COMPILE_LISTS = fileURLToPath(new URL("./ubo-compile-lists.mjs", import.meta.url));
const UBO_VERSION = /^UBO_VERSION="([^"]+)"$/m.exec(readFileSync(UBO_SCRIPT, "utf8"))?.[1];
const RECORDED = { uboVersion: "1.77.4-5", compiledMagic: 174, digest: "fa94b11ef68e5686936365bd5b193517ca017179aaa456100faee8b5db5a1b8c" };

test("the uBlock Origin release and what its packaged lists compile to match the record for compiledMagic, so an update can keep compiled lists", async (t) => {
  let built;
  try {
    built = await patchedUblock(UBO_SCRIPT);
  } catch (error) {
    if (error instanceof OfflineError) return t.skip(error.message);
    throw error;
  }
  try {
    const output = execFileSync(process.execPath, ["--no-warnings", COMPILE_LISTS, built.ext.href], { encoding: "utf8" });
    const { lists, ...rest } = JSON.parse(output);
    const compiled = { uboVersion: UBO_VERSION, ...rest };
    for (const key of ["ublock-filters", "easylist", "easyprivacy", "urlhaus-1"]) assert.ok(lists.includes(key), `${key} is compiled`);
    const problem =
      compiled.compiledMagic === RECORDED.compiledMagic
        ? `UBO_VERSION or what the packaged lists compile to changed, but compiledMagic is still ${RECORDED.compiledMagic}, so existing profiles would keep their old compiled lists. Raise compiledMagic in packages/ardiacore/scripts/ubo.sh and crates/ardia-app/resources/ubo.sh, run this test again, and record here the values it reports`
        : `compiledMagic changed: record ${JSON.stringify(compiled)} here`;
    assert.deepEqual(compiled, RECORDED, problem);
  } finally {
    built.remove();
  }
});
