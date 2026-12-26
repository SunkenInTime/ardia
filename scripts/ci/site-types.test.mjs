import assert from "node:assert/strict";
import { globSync, readFileSync, statSync } from "node:fs";
import { dirname, join, normalize } from "node:path";
import { test } from "node:test";
import { globToRegExp } from "./select-root-tests.mjs";
import { requirePackage } from "../lib/packages.cjs";

const { changes, site } = requirePackage("yaml").parse(readFileSync(".github/workflows/checks.yml", "utf8")).jobs;
const starts = JSON.parse(changes.steps.find((step) => step.id === "filter").env.FILTERS).site;
const NAMED = /(?:\b(from|import)\s*\(?\s*|\bnew URL\(\s*)["'](\.[^"']+)["']/g;
const ENDINGS = ["", ".ts", ".tsx", ".mjs", ".js", "/index.ts"];
const isFile = (path) => statSync(path, { throwIfNoEntry: false })?.isFile() ?? false;

const readFromOutside = () => [...new Set(globSync("apps/site/{astro.config.mjs,{src,scripts}/**/*.{ts,mjs,js,astro}}").flatMap((file) =>
  [...readFileSync(file, "utf8").matchAll(NAMED)]
    .map(([, imports, path]) => ({ imports, path: normalize(join(dirname(file), path)).replaceAll("\\", "/") }))
    .filter(({ path }) => !path.startsWith("apps/site/"))
    .map(({ imports, path }) => {
      const found = ENDINGS.map((ending) => path + ending).find(isFile);
      assert.ok(found || !imports, `${file} imports ${path}, which no file on disk matches`);
      return found;
    })
    .filter(Boolean)))].sort();

test("a site change runs both of the site's type checks", () => {
  assert.equal(changes.outputs.site, "${{ steps.filter.outcome != 'success' || steps.filter.outputs.site == 'true' }}");
  assert.match(site.if, /needs\.changes\.outputs\.site == 'true'/);
  const runs = site.steps.map((step) => step.run);
  for (const script of ["typecheck", "check"]) assert.ok(runs.includes(`pnpm -C apps/site ${script}`), script);
});

test("a file the site reads from elsewhere starts the site's type checks and is there for them", () => {
  const checkedOut = site.steps.find((step) => step.uses?.startsWith("actions/checkout@")).with["sparse-checkout"].split("\n");
  const outside = readFromOutside();
  assert.deepEqual(outside, ["crates/ardia-web-demo/src/seed/sites.rs", "packages/core/src/ingestKeys.ts"]);
  for (const file of outside) {
    assert.ok(starts.some((glob) => globToRegExp(glob).test(file)), `${file} starts the site job`);
    assert.ok(checkedOut.some((folder) => folder && file.startsWith(`${folder}/`)), `${file} is checked out for the site job`);
  }
});
