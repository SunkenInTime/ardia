#!/usr/bin/env node
import assert from "node:assert/strict";
import { FEATURE_CATEGORIES, FEATURES } from "../../../site/src/data/features.ts";
import { sceneNames, validateScene } from "./seed.mjs";
import { verificationOptions } from "./verify.mjs";

const catalog = new Map(FEATURES.map(item => [item.slug, item]));
const names = sceneNames();
const covered = new Set();
for (const slug of names) {
  try {
    const { default: scene } = await import(`./scenes/${slug}.mjs`);
    assert.ok(catalog.has(slug), "Missing from the feature catalog");
    validateScene(slug, scene);
    verificationOptions(slug, scene);
    covered.add(slug);
  } catch (error) {
    console.error(`${slug}: ${error.message}`);
    process.exitCode = 1;
  }
}

for (const { id, label } of FEATURE_CATEGORIES) {
  const items = FEATURES.filter(item => item.category === id);
  const desktop = items.filter(item => item.platforms.includes("mac"));
  const count = items.filter(item => covered.has(item.slug)).length;
  console.log(`${label}: ${count} filmable scenes, ${desktop.length} Mac features, ${items.length} total`);
}
console.log(`${covered.size}/${names.length} scenes filmable across ${FEATURES.length} catalog features`);
