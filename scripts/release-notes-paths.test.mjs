import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, statSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const self = relative(root, fileURLToPath(import.meta.url));

export function releaseNotesFolders(text) {
  const found = [];
  for (const raw of text.match(/[^\s"'`()=,:;]*release-notes\//g) ?? []) {
    const token = raw.replace(/^\$\{?root\}?\//, "");
    if (token.includes("$") || token.startsWith("/") || token === "release-notes/") continue;
    found.push(token.replace(/\/$/, ""));
  }
  return found;
}

function scannedFiles() {
  const listed = execFileSync("git", ["ls-files", "scripts", "scripts/release", ".github/workflows"], { cwd: root, encoding: "utf8" });
  return listed.split("\n").filter((file) => /\.(sh|mjs|cjs|js|py|ya?ml)$/.test(file) && file !== self);
}

test("the folder each release-notes path names is found from the script that names it", () => {
  assert.deepEqual(releaseNotesFolders('notes="$root/apps/site/src/content/release-notes/$version.md"'), ["apps/site/src/content/release-notes"]);
  assert.deepEqual(releaseNotesFolders('[ -f "docs/release-notes/$v.md" ]'), ["docs/release-notes"]);
  assert.deepEqual(releaseNotesFolders('"$dist/release-notes.md" and $notes_dir/release-notes/x and `/release-notes/#0.2`'), []);
});

test("every release-notes folder a release script or workflow names exists", () => {
  const missing = [];
  for (const file of scannedFiles()) {
    const text = readFileSync(join(root, file), "utf8");
    for (const folder of releaseNotesFolders(text)) {
      const base = folder.startsWith(".") ? dirname(join(root, file)) : root;
      const path = resolve(base, folder);
      if (!existsSync(path) || !statSync(path).isDirectory()) missing.push(`${file}: ${folder}`);
    }
  }
  assert.deepEqual(missing, [], "these scripts read release notes from a folder that isn't there; the notes live in apps/site/src/content/release-notes");
});
