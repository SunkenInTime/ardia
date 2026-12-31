import assert from "node:assert/strict";
import { globSync, readFileSync, statSync } from "node:fs";
import { dirname, join, normalize } from "node:path";
import { test } from "node:test";
import { plan } from "./plan.mjs";
import { workflows } from "./workflows.mjs";
const IMPORTED = /\b(from|import)\s*\(?\s*["'](\.[^"']+)["']/g;
const NAMED = /(?:\b(from|import)\s*\(?\s*|\bnew URL\(\s*)["'](\.[^"']+)["']/g;
const ENDINGS = ["", ".ts", ".tsx", ".mjs", ".js", "/index.ts"];
const isFile = (path) => statSync(path, { throwIfNoEntry: false })?.isFile() ?? false;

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

const web = workflows.ci.jobs.web;
for (const app of web.strategy.matrix.app) {
  test(`apps/${app} receives its type checks and external inputs`, () => {
    const run = web.steps.at(-1).run;
    assert.equal(plan([`apps/${app}/package.json`]).web, true);
    assert.equal(web.steps[0].with["sparse-checkout"], undefined);
    assert.match(run, /typecheck/);
    if (isFile(`apps/${app}/bloody.json`)) {
      assert.ok(isFile(`infra/${app}/deploy.sh`), `apps/${app} uses Bloody without infra/${app}/deploy.sh`);
      assert.match(run, /bloody\.json/);
      assert.match(run, /"infra\/\$APP\/deploy\.sh" build/);
    } else {
      assert.ok(isFile(`apps/${app}/package.json`), `apps/${app} is missing package.json`);
      assert.ok(
        isFile(`apps/${app}/package-lock.json`) || isFile(`apps/${app}/pnpm-lock.yaml`),
        `apps/${app} is missing a lockfile`,
      );
    }
    for (const file of readFromOutside(app)) {
      const path = file.replace("packages/core/src/", "spec/data/").replace("crates/ardia-web-demo/", "crates/web-demo/");
      assert.equal(plan([path]).web, true, path);
    }
  });
}
