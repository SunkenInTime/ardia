import assert from "node:assert/strict";
import { readdirSync } from "node:fs";
import { test } from "node:test";
import { app, functionBody, production, read } from "../../../scripts/lib/gpui-source.mjs";

const stores = (source) => source.match(/\bvalues\s*\.insert\(/g)?.length ?? 0;
const comparesReads = /\bnewest_reads\.get\(&?query\) != Some\(&read\)/;

test("Settings store an answer only where it is checked to be the newest read's (#18206)", () => {
  const folder = `${app}/settings_services`;
  const files = [`${folder}.rs`, ...readdirSync(new URL(`../../../${folder}`, import.meta.url)).filter((name) => name.endsWith(".rs")).map((name) => `${folder}/${name}`)];
  const sources = files.map((file) => production(read(file)));
  const checked = ["fetch_settings_value", "finish_read"].map((name) => sources.map((source) => functionBody(source, name)).find(Boolean));
  for (const body of checked) {
    const [before] = body.split(/\bvalues\s*\.insert\(/);
    assert.match(before, comparesReads);
    assert.equal(stores(body), 1);
  }
  assert.equal(sources.reduce((sum, source) => sum + stores(source), 0), checked.length, "store other answers through store_newest_answer");
});
