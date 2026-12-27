import assert from "node:assert/strict";
import { globSync, readFileSync, statSync } from "node:fs";
import { dirname, join, normalize } from "node:path";
import { test } from "node:test";
import { globToRegExp } from "./select-root-tests.mjs";
import { requirePackage } from "../lib/packages.cjs";

const { jobs } = requirePackage("yaml").parse(readFileSync(".github/workflows/checks.yml", "utf8"));
const filters = JSON.parse(jobs.changes.steps.find((step) => step.id === "filter").env.FILTERS);
const IMPORTED = /\b(from|import)\s*\(?\s*["'](\.[^"']+)["']/g;
const NAMED = /(?:\b(from|import)\s*\(?\s*|\bnew URL\(\s*)["'](\.[^"']+)["']/g;
const ENDINGS = ["", ".ts", ".tsx", ".mjs", ".js", "/index.ts"];
const isFile = (path) => statSync(path, { throwIfNoEntry: false })?.isFile() ?? false;

const APPS = {
  site: { scripts: ["typecheck", "check"], reads: ["crates/ardia-web-demo/src/seed/sites.rs", "packages/core/src/ingestKeys.ts"] },
  dashboard: { scripts: ["typecheck"], reads: ["apps/site/src/data/telemetry.ts", "packages/core/src/anonymousIdentity.ts"] },
};

const readFromOutside = (app) => [...new Set(globSync(`apps/${app}/{*.{ts,mjs},{src,scripts}/**/*.{ts,tsx,mjs,js,astro}}`).flatMap((file) =>
  [...readFileSync(file, "utf8").matchAll(file.includes(".test.") ? IMPORTED : NAMED)]
    .map(([, imports, path]) => ({ imports, path: normalize(join(dirname(file), path)).replaceAll("\\", "/") }))
    .filter(({ path }) => !path.startsWith(`apps/${app}/`))
    .map(({ imports, path }) => {
      const found = ENDINGS.map((ending) => path + ending).find(isFile);
      assert.ok(found || !imports, `${file} imports ${path}, which no file on disk matches`);
      return found;
    })
    .filter(Boolean)))].sort();

for (const [app, { scripts, reads }] of Object.entries(APPS)) {
  test(`a change in apps/${app} runs its type checks`, () => {
    assert.ok(filters[app].includes(`apps/${app}/**`));
    assert.match(jobs[app].if, new RegExp(`needs\\.changes\\.outputs\\.${app} == 'true'`));
    const runs = jobs[app].steps.map((step) => step.run);
    for (const script of scripts) assert.ok(runs.includes(`pnpm -C apps/${app} ${script}`), script);
  });

  test(`a file apps/${app} reads from elsewhere starts its type checks and is there for them`, () => {
    const checkedOut = jobs[app].steps.find((step) => step.uses?.startsWith("actions/checkout@")).with["sparse-checkout"].trim().split("\n");
    assert.deepEqual(readFromOutside(app), reads);
    for (const file of reads) {
      assert.ok(filters[app].some((glob) => globToRegExp(glob).test(file)), `${file} starts the ${app} job`);
      assert.ok(checkedOut.some((folder) => file.startsWith(`${folder}/`)), `${file} is checked out for the ${app} job`);
    }
  });
}
