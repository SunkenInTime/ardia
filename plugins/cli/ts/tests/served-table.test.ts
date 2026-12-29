import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { test } from "bun:test";
import { COMMAND_LABELS } from "../src/served.ts";
import { knownCommand, knownSubcommand } from "../src/telemetry-names.ts";

test("COMMAND_LABELS has one entry per command, includes argparse, and feeds telemetry-names", () => {
  const seen = new Set<string>();
  const problems: string[] = [];
  COMMAND_LABELS.forEach((label, index) => {
    const words = label.trim().split(/\s+/).filter((word) => word !== "");
    const shape = words.length === 1 || (words.length === 2 && (words[1] === "*" || /^[a-z][a-z-]*$/.test(words[1] as string)));
    if (!shape || label !== words.join(" ") || seen.has(label)) problems.push(`COMMAND_LABELS[${index}]: ${JSON.stringify(label)}`);
    seen.add(label);
  });
  assert.deepEqual(problems, []);
  assert.ok(seen.has("argparse"), "COMMAND_LABELS has no argparse entry");
  for (const label of COMMAND_LABELS) {
    const [command, sub] = label.split(" ");
    if (command !== undefined && !command.includes("-")) assert.equal(knownCommand(command), command);
    if (command !== undefined && !command.startsWith("--") && sub !== undefined && sub !== "*") assert.equal(knownSubcommand(sub), sub);
  }
  const here = path.dirname(fileURLToPath(import.meta.url));
  assert.equal(existsSync(path.join(here, "..", "assets", "served.txt")), false);
});
