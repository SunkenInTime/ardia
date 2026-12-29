import assert from "node:assert/strict";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const REPO = fileURLToPath(new URL("../../", import.meta.url));
const engineScripts = existsSync(join(REPO, "engine/scripts")) ? "engine/scripts" : "scripts/engine";
const WORKFLOWS = join(REPO, ".github/workflows");
const ENGINE = ["engine.yml", "engine-pgo.yml", "engine-seed.yml"];

function read(name) {
  return readFileSync(join(WORKFLOWS, name), "utf8").replace(/\r\n/g, "\n");
}

function jobs(text) {
  const body = text.slice(text.indexOf("\njobs:\n") + 7);
  const out = new Map();
  let current = null;
  for (const line of body.split("\n")) {
    const header = line.match(/^  ([A-Za-z0-9_-]+):\s*$/);
    if (header) {
      current = header[1];
      out.set(current, []);
    } else if (current) {
      out.get(current).push(line);
    }
  }
  return new Map([...out].map(([name, lines]) => [name, lines.join("\n")]));
}

function jobIf(job) {
  const lines = job.split("\n");
  const start = lines.findIndex((line) => /^    if: /.test(line));
  if (start < 0) return "";
  const parts = [lines[start].replace(/^    if: /, "")];
  for (const line of lines.slice(start + 1)) {
    if (!/^      /.test(line)) break;
    parts.push(line.trim());
  }
  return parts.join(" ");
}

function triggeredByPullRequests(text) {
  const on = text.slice(text.indexOf("\non:"), text.indexOf("\njobs:"));
  return /\n  pull_request(_target)?:/.test(on) || /\n  pull_request(_target)?\s*$/m.test(on);
}

function conjuncts(condition) {
  const text = condition.replace(/^\$\{\{\s*/, "").replace(/\s*\}\}\s*$/, "").trim();
  const parts = [];
  let depth = 0;
  let start = 0;
  for (let i = 0; i < text.length; i++) {
    if (text[i] === "(") depth++;
    else if (text[i] === ")") depth--;
    else if (depth === 0 && text.startsWith("&&", i)) {
      parts.push(text.slice(start, i).trim());
      start = i + 2;
    }
  }
  parts.push(text.slice(start).trim());
  return parts;
}

function trustedOnly(condition) {
  if (condition.startsWith("github.event_name == 'workflow_dispatch' &&") || condition.includes("github.event_name == 'schedule' && github.ref == 'refs/heads/main'") || condition.includes("&& (github.ref == 'refs/heads/main' &&")) return true;
  return conjuncts(condition).some((part) => part === "github.ref == 'refs/heads/main'" || part === "github.event_name != 'pull_request'");
}

function permissionsBlock(text, indent) {
  const lines = text.split("\n");
  const start = lines.findIndex((line) => line === `${indent}permissions:` || line.startsWith(`${indent}permissions: `));
  if (start < 0) return null;
  if (lines[start].trim() !== "permissions:") return lines[start];
  const block = [lines[start]];
  for (const line of lines.slice(start + 1)) {
    if (line.trim() === "") continue;
    if (!line.startsWith(`${indent}  `)) break;
    block.push(line);
  }
  return block.join("\n");
}

function effectivePermissions(text, job) {
  return permissionsBlock(job, "    ") ?? permissionsBlock(text.slice(0, text.indexOf("\njobs:")), "") ?? "permissions: write-all";
}

const WRITE_CREDENTIALS = [
  [/\$\{\{\s*secrets\./, "a secret"],
  [/^\s+environment:/m, "a deployment environment"],
  [/commit: (?!["']false["'])/, "a sticky disk it can commit"],
  [/uses: actions\/cache\/save@/, "a cache save outside its own namespace"],
  [/name: "\$\{\{ steps\.(pack|prefix)\.outputs/, "a Mac tree artifact"],
];

test("no engine workflow runs on pull_request_target", () => {
  for (const name of readdirSync(WORKFLOWS).filter((n) => n.endsWith(".yml"))) {
    if (!name.startsWith("engine")) continue;
    assert.doesNotMatch(read(name), /pull_request_target/, `${name} uses pull_request_target`);
  }
});

test("a job that can run for a pull request holds no write credential for anything main or a release reads", () => {
  let checked = 0;
  for (const name of ENGINE) {
    const text = read(name);
    if (!triggeredByPullRequests(text)) continue;
    for (const [job, body] of jobs(text)) {
      if (trustedOnly(jobIf(body))) continue;
      checked++;
      assert.doesNotMatch(effectivePermissions(text, body), /:\s*["']?write(-all)?["']?\s*$/m, `${name} ${job} can run for a pull request with a write permission`);
      for (const [pattern, what] of WRITE_CREDENTIALS) {
        if (job === "series" && pattern.source.startsWith("uses: actions\\/cache\\/save")) {
          const steps = body.split(/\n      - /).filter((step) => step.includes("actions/cache/save@"));
          assert.equal(steps.length, 1);
          assert.match(steps[0], /if: \$\{\{ github.event_name == 'push' &&/);
          continue;
        }
        if (pattern.source.startsWith("uses: actions\\/cache\\/save") && /key: engine-overlay-\$\{\{ env\.BRANCH_KEY \}\}/.test(body)) {
          const saves = body.match(/uses: actions\/cache\/save@[^\n]*\n(?:\s+with:\n)?(?:\s+[a-z-]+: [^\n]*\n)+/g) || [];
          for (const save of saves) {
            assert.match(save, /key: engine-overlay-\$\{\{ env\.BRANCH_KEY \}\}/, `${name} ${job} saves a cache outside its branch's overlay`);
          }
          continue;
        }
        assert.doesNotMatch(body, pattern, `${name} ${job} can run for a pull request and holds ${what}`);
      }
    }
  }
  assert.ok(checked >= 3, "the scan finds Engine CI's pull request jobs");
});

test("the trusted half of a workflow_run checks out only the default branch", () => {
  const text = read("pr-gate.yml");
  assert.match(text, /workflow_run:/);
  const checkouts = text.split(/\n      - /).filter((step) => /uses: actions\/checkout@/.test(step));
  assert.ok(checkouts.length > 0, "the scan finds Engine store's checkout");
  for (const step of checkouts) {
    const refs = [...step.matchAll(/^\s+ref: (.+)$/gm)].map((m) => m[1].trim());
    assert.deepEqual(refs, ["${{ github.event.repository.default_branch }}"], `a checkout in pr-gate.yml takes ${refs.join(", ") || "the triggering commit"}`);
  }
});

test("the Mac tree is fetched only from trusted runs", () => {
  const store = readFileSync(join(REPO, `${engineScripts}/ci/artifact_store.py`), "utf8");
  assert.match(store, /TRUSTED_EVENTS = \{"push", "workflow_dispatch", "schedule"\}/);
  assert.match(store, /head == \(run\.get\("repository"\) or \{\}\)\.get\("id"\)/);
});

test("only main's engine jobs publish, each in the main-only engine-publish environment", () => {
  const PUBLISHERS = /engine\/scripts\/ci\/(publish|commit-tables)\.sh|gh release (create|upload)|scripts\/(linux\/)?publish-engine\.sh|series-base-pack\.py publish/;
  let publishers = 0;
  for (const name of ENGINE) {
    const text = read(name);
    for (const [job, body] of jobs(text)) {
      if (!PUBLISHERS.test(body)) continue;
      publishers++;
      const condition = jobIf(body);
      assert.ok(condition.includes("github.event_name != 'pull_request'"), `${name} ${job} publishes without excluding pull requests`);
      assert.ok(["engine.yml", "engine-pgo.yml"].includes(name), `${name} ${job} publishes outside Engine CI`);
      if (name !== "pr-gate.yml") {
        assert.match(body, /^    environment: engine-publish$/m, `${name} ${job} publishes outside the engine-publish environment`);
        assert.ok(job === "tables" || condition.includes("github.ref == 'refs/heads/main'"), `${name} ${job} publishes from a ref other than main`);
      }
    }
  }
  assert.ok(publishers >= 3, "the scan finds main-tree, main-mac and tables");
  const publish = readFileSync(join(REPO, `${engineScripts}/ci/publish.sh`), "utf8");
  assert.match(publish, /\[ "\$\{GITHUB_REF:-\}" = refs\/heads\/main \] \|\|/);
  assert.match(publish, /merge-base --is-ancestor HEAD origin\/main/);
  assert.doesNotMatch(publish, /--clobber/, "a CI publish never replaces an asset a pending table row names");
  for (const call of publish.match(/scripts\/publish-engine\.sh"[^\n]*/g) || []) {
    assert.match(call, /--keep-assets/, "the Mac publisher runs without replacing assets");
  }
  assert.ok((publish.match(/scripts\/publish-engine\.sh"/g) || []).length >= 1, "the scan finds the Mac publisher call");
  const mac = readFileSync(join(REPO, "scripts/publish-engine.sh"), "utf8");
  assert.match(mac, /if \[ "\$keep" = 1 \]; then\n  run gh release upload "\$tag" -R "\$REPO" "\$\{assets\[@\]\}"\n/);
  assert.doesNotMatch(readFileSync(join(REPO, "scripts/build/linux/publish_engine.py"), "utf8"), /--clobber/);
});

test("Engine CI's Land App token opens the tables pull request, and can't write anything else", () => {
  const holders = [...jobs(read("engine.yml"))].filter(([, body]) => /LAND_APP_|TABLES_PR_TOKEN/.test(body));
  assert.deepEqual(holders.map(([job]) => job), ["tables"]);
  const steps = holders[0][1].split(/\n      - /);
  const minted = steps.findIndex((step) => step.includes("actions/create-github-app-token@"));
  assert.match(steps[minted], /^        if: \$\{\{ steps\.ready\.outputs\.open == 'true' && vars\.LAND_APP_ID != '' \}\}$/m, "without the App the job works as before");
  assert.match(steps[minted], /^        continue-on-error: true$/m, "an App that can't open pull requests falls back too");
  assert.deepEqual([...steps[minted].matchAll(/^          (permission-[a-z-]+): (\w+)$/gm)].map(([, name, level]) => [name, level]), [["permission-contents", "read"], ["permission-pull-requests", "write"]]);
  assert.doesNotMatch(steps[minted], /^          (owner|repositories):/m, "the token reaches this repository only");
  const users = steps.filter((step) => step.includes("steps.app.outputs.token"));
  assert.equal(users.length, 1);
  assert.match(users[0], /TABLES_PR_TOKEN: \$\{\{ steps\.app\.outputs\.token \}\}\n        run: engine\/scripts\/ci\/commit-tables\.sh /);
});

test("main's engine runs start only from main or a dispatch", () => {
  const text = read("engine.yml");
  const on = text.slice(text.indexOf("\non:"), text.indexOf("\npermissions:"));
  assert.match(on, /  push:\n    branches:\n      - main/);
  const events = [...on.matchAll(/^  ([a-z_]+):/gm)].map((m) => m[1]).sort();
  assert.deepEqual(events, ["pull_request", "push", "schedule", "workflow_dispatch"], "Engine CI's triggers");
  assert.match(text, /vars\.ENGINE_MAIN_PUBLISH == 'true'/);
});

test("the series base dispatch packs with read-only credentials and takes only patch data from a pull request", () => {
  const text = read("engine.yml");
  const on = text.slice(text.indexOf("\non:"), text.indexOf("\npermissions:"));
  assert.match(on, /workflow_dispatch:/);
  assert.match(text.slice(0, text.indexOf("\njobs:")), /\npermissions:\n  contents: read\n/);
  const all = jobs(text);
  for (const name of ["pack-linux", "pack-mac", "publish"]) {
    assert.ok(jobIf(all.get(name)).startsWith("github.event_name == 'workflow_dispatch' && inputs.task == 'series-base' &&"));
  }
  for (const job of ["pack-linux", "pack-mac"]) {
    const body = all.get(job);
    assert.ok(jobIf(body).includes("github.ref == 'refs/heads/main'"), `${job} runs off main`);
    assert.equal(permissionsBlock(body, "    "), null, `${job} widens its permissions`);
    for (const [pattern, what] of WRITE_CREDENTIALS) assert.doesNotMatch(body, pattern, `${job} holds ${what}`);
    assert.doesNotMatch(body, /GH_TOKEN|github\.token/, `${job} holds a token`);
    const steps = body.split(/\n      - /);
    const guard = steps.findIndex((step) => step.includes('[[ "$PR" =~ ^[1-9][0-9]*$ ]]'));
    const pr = steps.findIndex((step) => step.includes("ref: refs/pull/${{ inputs.pr }}/head"));
    assert.ok(guard >= 0 && pr > guard, `${job} checks the pull request number before it checks the pull request out`);
    assert.match(steps[pr], /persist-credentials: false/);
    assert.match(steps[pr], /sparse-checkout: engine\/patches$/);
    assert.match(steps[pr + 1], /engine\/scripts\/ci\/series_overlay\.py --from pr-series --to \. && rm -rf pr-series/);
    assert.ok(steps.slice(pr + 2).every((step) => !step.includes("pr-series")), `${job} runs something from the pull request`);
    assert.doesNotMatch(body, /run:[^\n]*\$\{\{ inputs\./, `${job} interpolates an input into a script`);
  }
  const publish = all.get("publish");
  assert.match(publish, /^    environment: engine-publish$/m);
  assert.match(effectivePermissions(text, publish), /^      contents: write$/m);
  assert.doesNotMatch(publish, /ref: /, "publish checks out the dispatched main commit");
  assert.doesNotMatch(publish, /run:[^\n]*\$\{\{ inputs\./, "publish interpolates an input into a script");
});
