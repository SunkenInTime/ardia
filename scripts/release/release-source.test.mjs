import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { workflows } from "../ci/workflows.mjs";
import "../lib/scratch-git.mjs";
import { testFolder } from "../lib/test-folder.mjs";

const script = fileURLToPath(new URL("release-source.sh", import.meta.url));
const dir = testFolder("release-source-");
const repo = join(dir, "repo");
mkdirSync(repo);
const git = (cwd, ...args) => {
  const result = spawnSync("git", ["-c", "user.name=release", "-c", "user.email=release@example.invalid", ...args], { cwd, encoding: "utf8" });
  assert.equal(result.status, 0, result.stderr);
  return result.stdout.trim();
};
const commit = (files) => {
  for (const [path, text] of Object.entries(files)) {
    if (text === null) {
      rmSync(join(repo, path));
      continue;
    }
    mkdirSync(dirname(join(repo, path)), { recursive: true });
    writeFileSync(join(repo, path), text, { mode: 0o755 });
  }
  git(repo, "add", "-A");
  git(repo, "commit", "-q", "--allow-empty", "-m", "change");
  return git(repo, "rev-parse", "HEAD");
};
const calls = (...paths) => paths.map((path) => `      - run: ${path}\n`).join("");

git(repo, "init", "-q", "-b", "main");
mkdirSync(join(repo, "scripts/release"), { recursive: true });
copyFileSync(script, join(repo, "scripts/release/release-source.sh"));
const first = commit({
  "scripts/release/promote-source.sh": '#!/usr/bin/env bash\necho "tag_sha=$PROMOTED" > "$1"\n',
  "scripts/build.sh": "",
  ".github/workflows/release.yml": calls("scripts/release/release-source.sh", "scripts/build.sh"),
  ".github/workflows/_os-macos.yml": calls("scripts/build.sh"),
  ".github/workflows/_os-linux.yml": calls("scripts/build.sh"),
  ".github/workflows/_os-windows.yml": calls("scripts/build.sh"),
});
const green = commit({});
const tip = commit({ "README.md": "newer" });
git(repo, "tag", "-m", "annotated", "marked", green);
git(repo, "checkout", "-q", "-b", "side", green);
const unmerged = commit({ "side.md": "not merged" });
git(repo, "checkout", "-q", "main");

let count = 0;
const pick = (env = {}) => {
  const out = join(dir, `out-${count++}`);
  const result = spawnSync("bash", [script, out], { cwd: repo, encoding: "utf8", env: { ...process.env, GITHUB_STEP_SUMMARY: "", COMMIT: "", FROM_RUN: "", GITHUB_SHA: tip, ...env } });
  return { ...result, out: existsSync(out) ? readFileSync(out, "utf8") : "" };
};
const refused = (env, pattern) => {
  const result = pick(env);
  assert.equal(result.status, 1, result.stdout + result.stderr);
  assert.match(result.stdout, pattern);
  assert.doesNotMatch(result.out, /source_sha=/);
};

test("a release builds main's dispatched commit unless it names an older one", () => {
  assert.equal(pick().out, `source_sha=${tip}\n`);
  assert.equal(pick({ COMMIT: green }).out, `source_sha=${green}\n`);
  assert.equal(pick({ COMMIT: tip }).out, `source_sha=${tip}\n`);
});

test("commit takes only a full lowercase SHA", () => {
  for (const COMMIT of ["main", "HEAD~1", "refs/heads/main", green.slice(0, 12), "A".repeat(40), `${green}0`, ` ${green}`, `${green}\n`, `${green}\n${tip}`, "--all", `$(touch ${join(dir, "ran")})`, "g".repeat(40)])
    refused({ COMMIT }, /^::error::commit must be a full 40-character lowercase commit SHA\n$/);
  assert.equal(existsSync(join(dir, "ran")), false);
});

test("commit must already be on main at or before the dispatched commit", () => {
  refused({ COMMIT: unmerged }, /isn't on main/);
  refused({ COMMIT: "0".repeat(40) }, /isn't on main/);
  refused({ COMMIT: tip, GITHUB_SHA: green }, /isn't on main/);
  refused({ COMMIT: git(repo, "rev-parse", "marked") }, /isn't on main/);
  refused({ COMMIT: git(repo, "rev-parse", `${green}^{tree}`) }, /isn't on main/);
});

test("commit and from_run can't be combined, and from_run releases the commit its dry run built", () => {
  refused({ COMMIT: green, FROM_RUN: "42", PROMOTED: green }, /can't be combined/);
  assert.equal(pick({ FROM_RUN: "42", PROMOTED: green }).out, `tag_sha=${green}\nsource_sha=${green}\n`);
});

test("a commit without a file the newer workflows call is refused, and other workflow changes only warn", () => {
  const added = commit({ "scripts/new.sh": "", ".github/workflows/_os-linux.yml": calls("scripts/build.sh", "scripts/new.sh", "scripts/typo.sh") });
  refused({ COMMIT: green, GITHUB_SHA: added }, /call files [0-9a-f]{40} doesn't have: scripts\/new\.sh\. Release a newer commit/);
  assert.equal(pick({ FROM_RUN: "42", PROMOTED: green, GITHUB_SHA: added }).status, 0, "a promotion runs no platform build");
  const later = commit({ "README.md": "later" });
  assert.equal(pick({ COMMIT: added, GITHUB_SHA: later }).stdout, `Releasing ${added}\n`);
  const reworded = commit({ ".github/workflows/_os-linux.yml": `${calls("scripts/build.sh")}\n` });
  const warned = pick({ COMMIT: added, GITHUB_SHA: reworded });
  assert.equal(warned.status, 0, warned.stdout + warned.stderr);
  assert.match(warned.stdout, /^::warning::.*_os-linux\.yml$/m);
  const publish = commit({ "scripts/tag.sh": "", ".github/workflows/release.yml": calls("scripts/release/release-source.sh", "scripts/tag.sh") });
  refused({ FROM_RUN: "42", PROMOTED: green, GITHUB_SHA: publish }, /scripts\/tag\.sh/);
});

test("a commit from before release-source.sh existed can still be promoted", () => {
  const before = commit({ "scripts/release/release-source.sh": null });
  const head = commit({ "scripts/release/release-source.sh": "" });
  assert.equal(pick({ FROM_RUN: "42", PROMOTED: before, GITHUB_SHA: head }).status, 0);
});

test("the site's downloads land on main's newest commit without running anything that commit changed", () => {
  const { env, run } = workflows.release.jobs.publish.steps.find((step) => step.name === "Update Nix pins and site downloads");
  const [origin, work, bin, temp, ran] = ["origin", "work", "bin", "temp", "main-ran"].map((name) => join(dir, name));
  git(dir, "clone", "-q", "--bare", repo, origin);
  git(dir, "clone", "-q", origin, work);
  git(work, "config", "user.name", "release");
  git(work, "config", "user.email", "release@example.invalid");
  const save = (files) => {
    for (const [path, text] of Object.entries(files)) {
      mkdirSync(dirname(join(work, path)), { recursive: true });
      writeFileSync(join(work, path), text, { mode: 0o755 });
    }
    git(work, "add", "-A");
    git(work, "commit", "-qm", "change");
    return git(work, "rev-parse", "HEAD");
  };
  const updater = (body) => `import { execFileSync } from "node:child_process";\nimport { readFileSync, writeFileSync } from "node:fs";\nimport { update } from "../lib/update.mjs";\nconst root = execFileSync("git", ["rev-parse", "--show-toplevel"], { encoding: "utf8" }).trim();\nconst pin = \`\${root}/packaging/nix/nightly.json\`;\n${body}`;
  const released = save({
    "packaging/nix/nightly.json": "old\n",
    "apps/site/src/data/release.json": "old\n",
    "scripts/lib/update.mjs": "export const update = (text) => `${text.trim()} updated\\n`;\n",
    "scripts/release/site-version.mjs": updater("writeFileSync(pin, update(readFileSync(pin, \"utf8\")));\n"),
  });
  const intrusion = `import { appendFileSync } from "node:fs";\nappendFileSync(${JSON.stringify(ran)}, "script");\n`;
  const newest = save({
    "packaging/nix/nightly.json": "newer\n",
    "scripts/lib/update.mjs": `${intrusion}export const update = (text) => text;\n`,
    "scripts/release/site-version.mjs": intrusion,
    ...Object.fromEntries(["post-checkout", "pre-commit", "commit-msg", "post-commit", "pre-push", "reference-transaction"].map((name) => [`hooks/${name}`, `#!/bin/bash\necho ${name} >> ${JSON.stringify(ran)}\n`])),
  });
  git(work, "push", "-q", "origin", "HEAD:main");
  git(work, "checkout", "-q", "--detach", released);
  git(work, "config", "core.hooksPath", join(temp, "site/hooks"));
  for (const path of [bin, temp]) mkdirSync(path);
  writeFileSync(join(bin, "gh"), "#!/bin/bash\n", { mode: 0o755 });
  const result = spawnSync("bash", ["-e", "-c", run], { cwd: work, encoding: "utf8", env: { ...process.env, ...env, PATH: `${bin}:${process.env.PATH}`, RUNNER_TEMP: temp, VERSION: "1.2.3-nightly.1" } });
  assert.equal(result.status, 0, result.stdout + result.stderr);
  assert.equal(existsSync(ran) ? readFileSync(ran, "utf8") : "", "", "main's newest commit ran code in the publish job");
  assert.equal(git(origin, "rev-parse", "main^"), newest);
  assert.equal(git(origin, "show", "main:packaging/nix/nightly.json"), "newer updated");
  assert.equal(git(origin, "diff", "--name-only", "main^", "main"), "packaging/nix/nightly.json");
  assert.equal(git(work, "rev-parse", "HEAD"), released, "the publish job stays on the release commit");
});
