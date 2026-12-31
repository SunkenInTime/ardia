import assert from "node:assert/strict";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { spawnSync } from "node:child_process";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { requirePackage } from "../lib/packages.cjs";
import "../lib/scratch-git.mjs";
import { testFolder } from "../lib/test-folder.mjs";

const YAML = requirePackage("yaml");

const { jobs } = YAML.parse(readFileSync(new URL("../../.github/workflows/_os-macos.yml", import.meta.url), "utf8"));
const cache = YAML.parse(readFileSync(new URL("../../.github/actions/rust-cache-save/action.yml", import.meta.url), "utf8"));
const root = fileURLToPath(new URL("../../", import.meta.url));

const git = (cwd, ...args) => {
  const result = spawnSync("git", ["-c", "user.name=release", "-c", "user.email=release@example.invalid", "-c", "init.defaultBranch=main", ...args], { cwd, encoding: "utf8" });
  assert.equal(result.status, 0, result.stderr);
};
const repo = (dir) => {
  mkdirSync(dir, { recursive: true });
  git(dir, "init", "-q");
  writeFileSync(join(dir, "Cargo.toml"), "[workspace]\n");
  git(dir, "add", ".");
  git(dir, "commit", "-q", "-m", "port");
};

test("release jobs check out the release commit and transfer only the staged archives", () => {
  for (const { steps } of Object.values(jobs)) {
    const checkouts = steps.filter((step) => step.uses?.startsWith("actions/checkout@"));
    assert.equal(checkouts.length, 1);
    assert.equal(checkouts[0].with["persist-credentials"], false);
    assert.equal(checkouts[0].with.ref, "${{ inputs.ref }}");
    assert.equal(checkouts[0].with.path, undefined);
  }
  const uploads = (job) => job.steps.filter((step) => step.uses?.startsWith("actions/upload-artifact@") && !step.if?.includes("inputs.mode == 'ci'")).map((step) => step.with.path);
  assert.deepEqual(uploads(jobs.build), ["${{ runner.temp }}/archive.tar"]);
  assert.deepEqual(uploads(jobs.sign), ["assets/"]);
  assert.match(jobs.build.steps.find((step) => step.name === "Unsigned application").run, /COPYFILE_DISABLE=1 tar --no-mac-metadata -cf "\$RUNNER_TEMP\/archive\.tar" -C "\$DIST" Ardia\.xcarchive provenance\.txt/);
});

test("the Mac release cache prunes transient files and leaves the checkout clean", () => {
  const workspace = testFolder("release-cache-");
  repo(workspace);
  mkdirSync(join(workspace, "scripts/ci"), { recursive: true });
  writeFileSync(join(workspace, "scripts/ci/cache-times.py"), readFileSync(join(root, "scripts/ci/cache-times.py")));
  writeFileSync(join(workspace, ".gitignore"), "/target\n");
  git(workspace, "add", ".");
  git(workspace, "commit", "-qm", "cache recorder");
  const drop = ["debug/doc/index.html", "debug/incremental/state", "debug/build/helper/out/helper.dSYM/file"];
  const keep = ["debug/build/app/hash/out/ardia", "debug/.fingerprint/hash/dep-bin-ardia", "debug/deps/libtest.rlib"];
  for (const file of [...drop, ...keep]) {
    const path = join(workspace, "target", file);
    mkdirSync(join(path, ".."), { recursive: true });
    writeFileSync(path, "data");
  }
  const script = cache.runs.steps.find((step) => step.name === "Prune transient Cargo artifacts").run;
  const result = spawnSync("bash", ["-ec", script], {
    cwd: workspace, env: { ...process.env, RUNNER_OS: "macOS", TIMES_FILE: cache.inputs.times_file.default, METAL_STAMP: "", XCODE: "" }, encoding: "utf8",
  });
  assert.equal(result.status, 0, result.stdout + result.stderr);
  for (const file of drop) assert.ok(!existsSync(join(workspace, "target", file)), file);
  for (const file of keep) assert.ok(existsSync(join(workspace, "target", file)), file);
  assert.ok(existsSync(join(workspace, cache.inputs.times_file.default)));
  assert.equal(spawnSync("git", ["status", "--porcelain"], { cwd: workspace, encoding: "utf8" }).stdout, "");
});
