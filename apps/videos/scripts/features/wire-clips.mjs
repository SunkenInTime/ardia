#!/usr/bin/env node
import { readFileSync, readdirSync, writeFileSync } from "node:fs";
import { parseArgs } from "node:util";
import ts from "typescript";
import { sceneNames } from "./seed.mjs";

function parse(source) {
  const file = ts.createSourceFile("features.ts", source, ts.ScriptTarget.Latest);
  if (file.parseDiagnostics.length) throw new Error(file.parseDiagnostics[0].messageText);
  return file;
}

export function wireCategory(source, updates) {
  const file = parse(source);
  const edits = [];
  const found = new Set();
  function visit(node) {
    if (!ts.isObjectLiteralExpression(node)) return ts.forEachChild(node, visit);
    const props = new Map(node.properties.map(prop => [prop.name?.text, prop]));
    const slug = props.get("slug")?.initializer?.text;
    if (!updates.has(slug)) return ts.forEachChild(node, visit);
    if (found.has(slug)) throw new Error(`Duplicate feature: ${slug}`);
    found.add(slug);
    const missing = [];
    for (const [key, value] of Object.entries(updates.get(slug))) {
      const prop = props.get(key);
      if (!prop) {
        const label = ts.isStringLiteral(props.get("slug").name) ? JSON.stringify(key) : key;
        missing.push(`${label}: ${JSON.stringify(value)}`);
      } else if (!ts.isPropertyAssignment(prop)) {
        throw new Error(`Expected a property assignment for ${slug}.${key}`);
      } else if (prop.initializer.text !== value) {
        edits.push([prop.initializer.getStart(file), prop.end, JSON.stringify(value)]);
      }
    }
    if (missing.length) {
      const end = node.properties.at(-1).end;
      const indent = " ".repeat(file.getLineAndCharacterOfPosition(node.properties[0].getStart(file)).character);
      const separator = ",\n" + indent;
      edits.push([end, end, separator + missing.join(separator)]);
    }
  }
  visit(file);
  for (const slug of updates.keys()) if (!found.has(slug)) throw new Error(`Missing literal feature entry: ${slug}`);
  for (const [start, end, text] of edits.sort(([a], [b]) => b - a)) source = source.slice(0, start) + text + source.slice(end);
  parse(source);
  return source;
}

async function main() {
  const { values } = parseArgs({ options: { "dry-run": { type: "boolean" } } });
  const { FEATURES } = await import("../../../site/src/data/features.ts");
  const media = new Set(readdirSync(new URL("../../../site/public/feature-clips/", import.meta.url)));
  const byCategory = new Map();
  let pairs = 0;
  for (const slug of sceneNames()) {
    if (!media.has(slug + ".mp4") || !media.has(slug + ".webp")) continue;
    const item = FEATURES.find(feature => feature.slug === slug);
    if (!item) throw new Error(`Unknown feature: ${slug}`);
    const { default: scene, clipAlt: namedAlt } = await import(`./scenes/${slug}.mjs`);
    const clipAlt = scene.clipAlt ?? namedAlt ?? item.clipAlt ?? item.summary;
    if (!clipAlt.trim()) throw new Error(`Missing clipAlt: ${slug}`);
    const clip = `/feature-clips/${slug}.mp4`, poster = `/feature-clips/${slug}.webp`;
    pairs++;
    if (item.clip === clip && item.poster === poster && item.clipAlt === clipAlt) continue;
    if (!byCategory.has(item.category)) byCategory.set(item.category, new Map());
    byCategory.get(item.category).set(slug, { clip, poster, clipAlt });
  }
  const changes = [];
  for (const [category, updates] of byCategory) {
    const file = new URL(`../../../site/src/data/features/${category}.ts`, import.meta.url);
    const source = readFileSync(file, "utf8");
    changes.push({ file, content: wireCategory(source, updates) });
    console.log(`${category}: ${[...updates.keys()].join(", ")}`);
  }
  if (!values["dry-run"]) for (const { file, content } of changes) writeFileSync(file, content);
  console.log(`${pairs} complete pairs, ${changes.length} category files ${values["dry-run"] ? "would change" : "updated"}`);
}

if (import.meta.main) await main();
