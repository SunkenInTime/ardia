#!/usr/bin/env node
import { readFileSync, writeFileSync } from "node:fs";
import { domainToASCII } from "node:url";
import { fileURLToPath } from "node:url";

const RULES_PER_LINE = 48;
const source = process.argv[2];
if (!source || source === "--help") {
  console.log("usage: node scripts/psl.mjs <public_suffix_list.dat> regenerates src/psl.ts from https://publicsuffix.org/list/public_suffix_list.dat");
  process.exit(source ? 0 : 1);
}

const text = readFileSync(source, "utf8");
const version = /^\/\/ VERSION: (\S+)$/m.exec(text)?.[1] ?? "unknown";
if (!text.includes("===BEGIN ICANN DOMAINS===") || !text.includes("===BEGIN PRIVATE DOMAINS===")) {
  console.error("the list needs both its ICANN and PRIVATE sections");
  process.exit(1);
}

function ascii(rule) {
  const prefix = rule.startsWith("!") ? "!" : rule.startsWith("*.") ? "*." : "";
  const name = rule.slice(prefix.length);
  const encoded = domainToASCII(name);
  if (!encoded) throw new Error(`can't encode the rule ${rule}`);
  return prefix + encoded;
}

const rules = new Set();
for (const line of text.split("\n")) {
  const rule = line.trim().split(/\s/)[0];
  if (!rule || rule.startsWith("//")) continue;
  const lower = rule.toLowerCase();
  rules.add(lower);
  rules.add(ascii(lower));
}

const sorted = [...rules].sort();
const lines = [];
for (let at = 0; at < sorted.length; at += RULES_PER_LINE) lines.push(`  ${JSON.stringify(sorted.slice(at, at + RULES_PER_LINE).join(" "))},`);
const out = [
  `export const PUBLIC_SUFFIX_VERSION = ${JSON.stringify(version)};`,
  "",
  "export const PUBLIC_SUFFIX_RULES: readonly string[] = [",
  ...lines,
  '].join(" ").split(" ");',
  "",
].join("\n");
writeFileSync(fileURLToPath(new URL("../src/psl.ts", import.meta.url)), out);
console.log(`wrote ${sorted.length} rules from list ${version}`);
