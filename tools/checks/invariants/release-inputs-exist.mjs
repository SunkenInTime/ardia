import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { test } from "node:test";
import { files, read, root } from "../../../scripts/lib/gpui-source.mjs";

const checkedPaths = (source) =>
  [...source.matchAll(/\brelease_inputs=\(([^)]*)\)|\bstatus --porcelain -- ((?:(?:[\w./-]+|"[\w./-]+"|'[\w./-]+') ?)+)/g)]
    .flatMap(([, list, inline]) => (list ?? inline).split(/\s+/).map((path) => path.replace(/^(["'])(.*)\1$/, "$2")))
    .filter((path) => path && !/^\d*$/.test(path));

test("a script that asks git whether its inputs are committed names only paths git tracks", () => {
  assert.deepEqual(checkedPaths('dirty="$(git -C "$root" status --porcelain -- version.env packages || true)"'), ["version.env", "packages"]);
  assert.deepEqual(checkedPaths("release_inputs=(crates engine\n  scripts/lib)\n"), ["crates", "engine", "scripts/lib"]);
  assert.deepEqual(checkedPaths('git status --porcelain -- crates Cargo.toml 2>/dev/null'), ["crates", "Cargo.toml"]);
  assert.deepEqual(checkedPaths(`git status --porcelain -- crates "packages" 'spec/data' 2>/dev/null`), ["crates", "packages", "spec/data"]);
  assert.deepEqual(checkedPaths(`release_inputs=("crates" 'engine')`), ["crates", "engine"]);
  assert.deepEqual(checkedPaths('git status --porcelain -- "${release_inputs[@]}" "$notes"'), []);
  const tracked = execFileSync("git", ["-C", root, "ls-files", "-z"], { encoding: "utf8", maxBuffer: 64 * 1024 * 1024 }).split("\0");
  const known = new Set(tracked.flatMap((path) => path.split("/").map((_, index, parts) => parts.slice(0, index + 1).join("/"))));
  const checked = new Map(files("scripts", (path) => path.endsWith(".sh")).map((path) => [path, checkedPaths(read(path))]).filter(([, paths]) => paths.length));
  for (const path of ["scripts/release/release.sh", "scripts/release/archive.sh", "scripts/build/linux/release.sh"]) {
    assert.ok(checked.get(path)?.includes("crates"), `${path} refuses uncommitted crates`);
  }
  const missing = [...checked].flatMap(([path, paths]) => paths.filter((name) => !known.has(name)).map((name) => `${path}: ${name}`));
  assert.deepEqual(missing, [], "git status says nothing about a path that is gone, so a moved folder passes as committed");
});
