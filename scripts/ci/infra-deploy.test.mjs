import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmodSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { requirePackage } from "../lib/packages.cjs";

const YAML = requirePackage("yaml");
const repoFile = (path) => readFileSync(new URL(`../../${path}`, import.meta.url), "utf8");
const lib = fileURLToPath(new URL("../../infra/lib.sh", import.meta.url));
const TOOL = "hexclave-cli/node_modules/.bin/hexclave";
const unixTest = (name, run) => test(name, { skip: process.platform === "win32" && "deploys run on macOS and Linux" }, run);

function program(path, text) {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, `#!/bin/sh\n${text}\n`);
  chmodSync(path, 0o755);
}

function infra(t, { installed = false, npm = "" } = {}) {
  const dir = mkdtempSync(join(tmpdir(), "infra-lib-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const log = join(dir, "calls.log");
  writeFileSync(log, "");
  copyFileSync(lib, join(dir, "lib.sh"));
  const tool = join(dir, TOOL);
  const works = `echo "hexclave $*" >> "${log}"`;
  if (installed) program(tool, works);
  program(join(dir, "bin/made-tool"), works);
  program(join(dir, "bin/npm"), `echo "npm $*" >> "${log}"; ${npm || `mkdir -p "${dirname(tool)}" && cp "${join(dir, "bin/made-tool")}" "${tool}"`}`);
  program(join(dir, "bin/npx"), `echo "npx $*" >> "${log}"`);
  const env = { ...process.env, PATH: `${join(dir, "bin")}:${process.env.PATH}` };
  delete env.HEXCLAVE;
  const run = (extra = {}) => {
    const result = spawnSync("bash", ["-c", `set -euo pipefail; . "${join(dir, "lib.sh")}"; hexclave_deploy --service site`], { encoding: "utf8", env: { ...env, ...extra } });
    return { ...result, calls: readFileSync(log, "utf8").trim().split("\n").filter(Boolean) };
  };
  return { dir, run, tool };
}

const deployed = /^hexclave deploy --cloud-project-id \S+ --service site$/;

unixTest("a deploy without the tool installs it from the lockfile and never through npx", (t) => {
  const { dir, run } = infra(t);
  const { status, calls, stderr } = run();
  assert.equal(status, 0, stderr);
  assert.equal(calls.length, 2, calls.join("\n"));
  assert.equal(calls[0], `npm ci --prefix ${dir}/hexclave-cli --ignore-scripts --no-audit --no-fund`);
  assert.match(calls[1], deployed);
});

unixTest("a failed install stops the deploy", (t) => {
  const { run, tool } = infra(t, { npm: "exit 7" });
  const { status, calls } = run();
  assert.notEqual(status, 0);
  assert.equal(calls.length, 1, calls.join("\n"));
  assert.equal(existsSync(tool), false);
});

unixTest("an installed tool or a named one is used as it is", (t) => {
  const { run } = infra(t, { installed: true });
  const first = run();
  assert.equal(first.status, 0, first.stderr);
  assert.equal(first.calls.length, 1);
  assert.match(first.calls[0], deployed);
  const named = run({ HEXCLAVE: "made-tool --quiet" });
  assert.match(named.calls.at(-1), /^hexclave --quiet deploy /);
});

for (const service of ["docs", "dashboard"]) {
  test(`${service} builds on the runner without the deploy key and Hexclave only unpacks the result`, () => {
    const { steps } = YAML.parse(repoFile(".github/workflows/deploy.yml")).jobs[service];
    const build = steps.findIndex((step) => step.run === `infra/${service}/deploy.sh build`);
    const deploy = steps.findIndex((step) => step.run === `infra/${service}/deploy.sh deploy`);
    assert.ok(build >= 0 && build < deploy);
    const keyed = steps.filter((step) => JSON.stringify(step).includes("secrets."));
    assert.deepEqual(keyed, [steps[deploy]]);
    const stages = repoFile(`infra/${service}/Dockerfile`).split(/^FROM /m).slice(1);
    const runtime = stages.at(-1);
    assert.match(runtime, /^ADD app\.tar \.\/$/m);
    assert.doesNotMatch(runtime, /^(?:RUN|COPY)\b/m);
    assert.equal(runtime.split("\n")[0], stages[0].split("\n")[0].replace(" AS build", ""));
  });
}

unixTest("a failed image build leaves no earlier app.tar to deploy", (t) => {
  const { dir } = infra(t);
  program(join(dir, "bin/docker"), "exit 9");
  writeFileSync(join(dir, "app.tar"), "old");
  const { status } = spawnSync("bash", ["-c", `set -euo pipefail; . "${join(dir, "lib.sh")}"; build_app_tar "${dir}" "${dir}"`], { env: { ...process.env, PATH: `${join(dir, "bin")}:${process.env.PATH}` } });
  assert.equal(status, 9);
  assert.equal(existsSync(join(dir, "app.tar")), false);
});
