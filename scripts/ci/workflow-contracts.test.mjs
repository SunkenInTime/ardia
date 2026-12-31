import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { globSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { requirePackage } from "../lib/packages.cjs";
import { discoverTestFiles, parseRunnerArgs } from "../../plugins/cli/ts/scripts/test-runner.ts";
import { earlierRuns } from "./check-reuse.mjs";

const { parse } = requirePackage("yaml");

const ROOT = fileURLToPath(new URL("../../", import.meta.url));
const read = (path) => readFileSync(`${ROOT}${path}`, "utf8");
const workflow = (name) => parse(read(`.github/workflows/${name}`), { merge: true });

test("Windows Defender exclusions run in Windows PowerShell, since pwsh loads them through a slow compatibility session", () => {
  const slow = ({ run = "", shell }) => /\bAdd-MpPreference\b/.test(run) && shell !== "powershell" && !/\bpowershell\.exe\b/.test(run);
  assert.ok(slow({ shell: "pwsh", run: "Add-MpPreference -ExclusionPath $paths" }));
  assert.ok(slow({ run: "Add-MpPreference -ExclusionPath $paths" }));
  assert.ok(!slow({ shell: "bash", run: "cat <<'PS' >a.ps1\nAdd-MpPreference\nPS\npowershell.exe -File a.ps1" }));
  const steps = globSync([".github/workflows/*.yml", ".github/actions/*/action.yml"], { cwd: ROOT }).flatMap((file) => {
    const { jobs, runs } = parse(read(file), { merge: true });
    return Object.entries(jobs ?? { action: runs }).flatMap(([job, { steps: listed = [] }]) => listed.map((step) => ({ ...step, where: `${file} ${job}` })));
  });
  assert.ok(steps.filter(({ run = "" }) => run.includes("Add-MpPreference")).length > 0);
  assert.deepEqual(steps.filter(slow).map(({ where }) => where), []);
});

test("vouch commands never share a concurrency group, which would drop all but the newest one waiting", () => {
  const { concurrency, jobs } = workflow("pr-gate.yml");
  assert.equal(concurrency, undefined);
  assert.equal(jobs.manage.concurrency, undefined);
});

test("a Mac engine seed chunk counts as finished only when its build succeeded", () => {
  const action = parse(read(".github/actions/engine-seed-mac/action.yml"));
  const job = action.runs;
  const built = "steps.build.outputs.result == 'built'";
  assert.equal(action.outputs.done.value, `\${{ ${built} }}`);
  const pack = job.steps.find(({ run = "" }) => run.includes("'--complete'"));
  assert.ok(pack.run.includes(`${built} && '--complete'`));
  const finished = job.steps.find(({ with: { name = "" } = {} }) => name.endsWith("}}-index"));
  assert.ok(finished.if.includes(built), finished.if);
});

test("a Mac engine tree's index is uploaded only after every part it lists", () => {
  for (const file of ["engine.yml", "engine-seed-mac"]) {
    const steps = file.endsWith(".yml") ? Object.values(workflow(file).jobs) : [parse(read(".github/actions/engine-seed-mac/action.yml")).runs];
    const uploads = steps
      .map(({ steps }) => steps.filter(({ uses = "", with: { path = "" } = {} }) => uses.startsWith("actions/upload-artifact@") && /MAC_(?:PARTS|INDEX)/.test(path)))
      .find((steps) => steps.length);
    const isIndex = ({ with: { path } }) => path.includes("MAC_INDEX");
    const parts = uploads.filter((step) => !isIndex(step));
    assert.ok(parts.length >= 2, `${file} uploads its parts`);
    assert.ok(uploads.some(isIndex), `${file} uploads its index`);
    for (const index of uploads.filter(isIndex)) {
      assert.ok(uploads.indexOf(index) >= parts.length, `${file} uploads the index last`);
      const needs = (id) => index.if.includes(`steps.${id}.outcome == 'success'`);
      assert.ok(!/\b(?:always|cancelled)\(\)/.test(index.if) || parts.every(({ id }) => needs(id)), `${file}: ${index.if}`);
    }
  }
});

test("every Windows engine step that runs gn or a compiler mounts the toolchain's case-insensitive view first", () => {
  const code = (path) => read(path).split("\n").filter((line) => !/^\s*#/.test(line)).join("\n");
  for (const step of ["engine/windows/02-gn-args.sh", "engine/windows/05-build.sh", "engine/windows/06-package.sh"]) {
    const text = code(step);
    const mount = text.indexOf("engine/windows/toolchain-mount.sh");
    const tool = text.search(/^[^"'\n]*\b(?:gn gen|gn args|autoninja|siso|ninja|llvm-\w+|lld-link|makensis)\b/m);
    assert.ok(mount >= 0, `${step} mounts the toolchain`);
    assert.ok(tool < 0 || mount < tool, `${step} mounts the toolchain before it runs a tool`);
  }
});

test("a Windows engine job reinstalls a package dpkg only half knows, and skips apt when all are installed", () => {
  const install = read("engine/scripts/ci/tree.sh").match(/^win_packages\(\) \{\n[\s\S]*?\n\}$/m)?.[0];
  assert.ok(install, "tree.sh defines win_packages");
  const asked = (status) => {
    const stubs = `dpkg-query() { [ "$4" != fuse3 ] || { ${status}; return; }; echo 'install ok installed'; }\nsudo() { echo "$*"; }`;
    const run = spawnSync("bash", ["-euo", "pipefail", "-c", `${stubs}\n${install}\nwin_packages`], { encoding: "utf8" });
    assert.equal(run.status, 0, run.stderr);
    return run.stdout.includes("apt-get");
  };
  assert.equal(asked("echo 'install ok installed'"), false);
  for (const status of ["echo 'install ok unpacked'", "echo 'deinstall ok config-files'", "return 1"]) assert.equal(asked(status), true, status);
});

function announced(t, { run }) {
  const dir = mkdtempSync(join(tmpdir(), "engine-notice-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const summary = join(dir, "summary.md");
  const { status, stdout, stderr } = spawnSync("bash", ["--norc", "-e", "-c", run], { encoding: "utf8", env: { PATH: process.env.PATH, GITHUB_STEP_SUMMARY: summary } });
  assert.equal(status, 0, stderr);
  return { notice: stdout, summary: readFileSync(summary, "utf8") };
}

test("a pull request whose engine build waits for /engine says so in a notice and the job summary", async (t) => {
  const { steps } = workflow("engine.yml").jobs.gate;
  const { script } = steps.find(({ id }) => id === "decide").with;
  const AsyncFunction = (async () => {}).constructor;
  const decide = async ({ permission = "read", base = "main", head = "a" } = {}) => {
    const outputs = {};
    const summary = { addRaw: () => summary, write: async () => {} };
    const core = { setOutput: (name, value) => (outputs[name] = value), info: () => {}, summary };
    const pull = { number: 5, user: { login: "engine-notice-stranger" }, base: { ref: base }, head: { sha: head } };
    const github = {
      rest: { pulls: { get: async () => ({ data: pull }) }, repos: { getCollaboratorPermissionLevel: async () => ({ data: { permission } }) } },
      paginate: async () => [],
    };
    const context = { repo: { owner: "o", repo: "r" }, payload: { pull_request: { number: 5, head: { sha: "a" } } } };
    await new AsyncFunction("require", "process", "github", "context", "core", script)(createRequire(import.meta.url), { env: { GITHUB_WORKSPACE: ROOT } }, github, context, core);
    return outputs;
  };
  assert.deepEqual(await decide(), { run: "false", awaiting: "true" });
  assert.deepEqual(await decide({ permission: "write" }), { run: "true" });
  assert.deepEqual(await decide({ base: "release" }), { run: "false" });
  assert.deepEqual(await decide({ head: "b" }), { run: "false" });

  const step = steps.find((entry) => entry.if === "steps.decide.outputs.awaiting == 'true'");
  assert.ok(step, "the gate announces a build that waits for /engine");
  const { notice, summary } = announced(t, step);
  assert.match(notice, /^::notice::Engine build skipped — comment \/engine to trigger a build\b/);
  assert.match(summary, /^Engine build skipped — comment \/engine to trigger a build\b/);

  const draft = steps.find(({ id }) => id === "draft").with.script;
  assert.match(draft, /core\.notice\("[^"]*comment \/engine/);
  assert.match(draft, /core\.summary\.addRaw\("[^"]*`\/engine`/);
});

test("a pull request says that engine builds and /engine are off while ENGINE_CI_ENABLED isn't true", (t) => {
  const { checks, gate } = workflow("engine.yml").jobs;
  assert.ok(gate.if.includes("vars.ENGINE_CI_ENABLED == 'true' && "), gate.if);
  const step = checks.steps.find((entry) => entry.if === "github.event_name == 'pull_request' && vars.ENGINE_CI_ENABLED != 'true'");
  assert.ok(step, "Engine CI's checks announce that the gate is off");
  const { notice, summary } = announced(t, step);
  assert.match(notice, /^::notice::Engine build skipped — /);
  for (const text of [notice, summary]) {
    for (const part of ["Engine build skipped", "/engine", "ENGINE_CI_ENABLED", "scripts/dev/agent/start-workflow engine.yml --ref <branch>"]) assert.ok(text.includes(part), part);
  }
});

const DEFAULT_BRANCH = "${{ github.event.repository.default_branch }}";
const onPull = ({ if: condition = "true" }) => new Function("github", `return ${String(condition).replace(/^\$\{\{|\}\}$/g, "")}`)({ event_name: "pull_request" });
const reuseCall = ({ run = "" }) => run.match(/^node (?:([\w-]+)\/)?scripts\/ci\/([\w-]+-reuse)\.mjs(?: (?!-)(\w+))?(?: --record)?$/);
const modulesOf = (path) => [path, ...[...read(path).matchAll(/ from "\.\/([^"]+)"/g)].flatMap(([, name]) => modulesOf(`scripts/ci/${name}`))];

function unpinned(steps) {
  return steps.filter(({ run = "" }) => run.includes("-reuse.mjs")).filter((step) => {
    const [, path, script] = reuseCall(step) ?? [];
    if (!script || !step.if?.startsWith("github.event_name == 'pull_request'")) return true;
    const checkouts = steps.slice(0, steps.indexOf(step)).filter((other) => other.uses?.startsWith("actions/checkout@") && onPull(other));
    const there = checkouts.filter((checkout) => checkout.with.path === path);
    const { ref, repository, "sparse-checkout": listed = "" } = there[0]?.with ?? {};
    const files = listed.trim().split("\n");
    return there.length !== 1 || there[0] !== checkouts.at(-1) || ref !== DEFAULT_BRANCH || repository !== undefined ||
      !modulesOf(`scripts/ci/${script}.mjs`).every((file) => files.includes(`/${file}`));
  });
}

const reusing = globSync(".github/workflows/*.{yml,yaml}", { cwd: ROOT }).flatMap((file) => {
  const { name, jobs } = parse(read(file), { merge: true });
  return Object.entries(jobs ?? {}).filter(([, { steps = [] }]) => steps.some(({ run = "" }) => run.includes("-reuse.mjs"))).map(([job, { steps }]) => ({ file, name, job, steps }));
});

test("a pull request runs the default branch's copy of every reuse script, never its own", () => {
  for (const { file, job, steps } of reusing) {
    assert.deepEqual(unpinned(steps).map(({ run }) => run), [], `${file} ${job}`);
    const at = steps.findIndex((step) => step.uses?.startsWith("actions/checkout@") && step.with.ref === DEFAULT_BRANCH);
    const broken = (change) => {
      const copy = structuredClone(steps);
      change(copy, copy[at]);
      return unpinned(copy).length;
    };
    const calls = steps.filter(reuseCall).length;
    assert.ok(calls >= 2, `${file} records and looks up`);
    for (const [why, change] of [
      ["the pull request's own commit", (_, pinned) => delete pinned.with.ref],
      ["a chosen commit", (_, pinned) => { pinned.with.ref = "${{ github.event.pull_request.head.sha }}"; }],
      ["another repository", (_, pinned) => { pinned.with.repository = "${{ github.event.pull_request.head.repo.full_name }}"; }],
      ["another folder", (_, pinned) => { pinned.with.path = "elsewhere"; }],
      ["a checkout pushes alone get", (_, pinned) => { pinned.if = "github.event_name == 'push'"; }],
      ["a missing module", (_, pinned) => { pinned.with["sparse-checkout"] = pinned.with["sparse-checkout"].replace("/scripts/ci/check-reuse.mjs\n", ""); }],
      ["a later checkout over it", (copy, pinned) => copy.splice(at + 1, 0, { uses: pinned.uses, with: {} })],
    ]) assert.equal(broken(change), calls, `${file}: ${why}`);
  }
});

test("every reuse script counts only runs of the workflow file that calls it", async () => {
  const callers = new Map();
  for (const { file, name, steps } of reusing) {
    for (const [, , script, kind = ""] of steps.map(reuseCall).filter(Boolean)) callers.set(`${script} ${kind}`, { file, name, script, kind });
  }
  const scripts = globSync("scripts/ci/*-reuse.mjs", { cwd: ROOT }).filter((path) => path !== join("scripts", "ci", "check-reuse.mjs"));
  assert.equal(new Set([...callers.values()].map(({ script }) => script)).size, scripts.length, "every reuse script has a workflow");
  assert.equal(callers.size, reusing.length, "no two workflows share a lookup");
  const connection = (nodes) => ({ totalCount: nodes.length, nodes });
  for (const { file, name, script, kind } of callers.values()) {
    const { earlierRuns: ownRuns, WORKFLOWS } = await import(`./${script}.mjs`);
    if (WORKFLOWS) assert.deepEqual(Object.keys(WORKFLOWS).sort(), [...callers.values()].filter((other) => other.script === script).map((other) => other.kind).sort());
    const found = (from) => {
      const nodes = [{
        createdAt: new Date(1_000).toISOString(), workflowRun: { databaseId: 1, event: "pull_request", file: from, workflow: { name } },
        checkRuns: connection([]), ready: connection([]), draft: connection([]),
      }];
      const repository = { pullRequest: { headRefOid: "s", baseRefName: "main", timelineItems: { nodes: [] } }, object: { associatedPullRequests: connection([]), checkSuites: connection(nodes) } };
      const options = { repository, sha: "s", number: 7, defaultBranch: "main", runId: 99, now: 2_000 };
      return (WORKFLOWS ? earlierRuns({ ...WORKFLOWS[kind], ...options }) : ownRuns(options)).length;
    };
    assert.equal(found({ path: file }), 1, `${script} ${kind} finds ${file}`);
    for (const other of [...reusing.map((entry) => entry.file).filter((path) => path !== file), ".github/workflows/posing.yml"]) assert.equal(found({ path: other }), 0, `${script} ${kind} takes ${other} for ${file}`);
    assert.equal(found(null), 0, `${script} ${kind} accepts an unknown file`);
  }
});

test("Linux CI runs every engine fixture beside the build, and its test job keeps the script and launch checks", () => {
  const { fixtures, test: checks } = workflow("_os-linux.yml").jobs;
  const commands = (job) => job.steps.flatMap(({ run }) => run?.split("\n") ?? []);
  assert.equal(fixtures.if, "inputs.mode == 'ci'");
  assert.equal(fixtures.needs, undefined);
  assert.equal(fixtures.strategy, undefined);
  assert.equal(fixtures["runs-on"], "blacksmith-8vcpu-ubuntu-2404");
  assert.doesNotMatch(JSON.stringify(fixtures), /download-artifact|continue-on-error/);
  assert.deepEqual(fixtures.steps.filter((step) => step.if), []);
  const [tools, rust, ...run] = commands(fixtures);
  assert.equal(rust, "scripts/ci/rustup.sh toolchain install --profile minimal");
  assert.deepEqual(run, ['engine/scripts/linux-fixtures.sh --logs "$RUNNER_TEMP/fixtures"']);

  const required = tools.match(/^for tool in (.+); do command -v "\$tool"; done$/)[1].split(" ");
  const files = globSync(["engine/{linux,desktop,patches/build}/tests/test_*.py", "engine/chromium/src/chrome/browser/ardia/tests/test_*.py"], { cwd: ROOT });
  const skips = files.flatMap((file) => read(file).match(/^.*skipUnless\(.*$/gm) ?? []).filter((line) => !line.includes("darwin"));
  const optional = new Set(skips.flatMap((line) => [...line.matchAll(/which\(["']([^"']+)["']\)/g)].map(([, tool]) => tool)));
  assert.deepEqual([...optional].filter((tool) => !required.includes(tool)).sort(), ["appstreamcli", "makepkg", "vercmp"]);

  const kept = commands(checks);
  assert.ok(!kept.some((line) => line.includes("linux-fixtures.sh")));
  for (const line of [
    "readelf -h bins/libardia_app_host.so",
    'node --test "scripts/build/linux/*.test.mjs"',
    'python3 -m unittest discover -s scripts/build/linux -p "test_*.py"',
    'scripts/ci/desktop.sh linux-smoke --app "$RUNNER_TEMP/ardia" --out "$RUNNER_TEMP/smoke" --require-ubo',
  ]) assert.ok(kept.includes(line), line);
});

test("macOS CI gives the native test runner every workspace crate, with goldens checked and their diffs kept", (t) => {
  const { steps, "timeout-minutes": limit } = workflow("_os-macos.yml").jobs.build;
  const native = steps.find((step) => step.name === "Native tests");
  const lines = native.run.split("\n");
  assert.equal(native.if, "inputs.mode == 'ci'");
  assert.equal(native.env.ARDIA_GOLDENS, "check");
  assert.ok(native.env.GPUI_TESTS_DEADLINE / 60 < native["timeout-minutes"] && native["timeout-minutes"] < limit);
  const upload = steps[steps.indexOf(native) + 1];
  assert.equal(upload.if, "failure() && inputs.mode == 'ci'");
  assert.equal(upload.with.path, native.env.ARDIA_GOLDENS_OUT);

  const dir = mkdtempSync(join(tmpdir(), "macos-native-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  writeFileSync(join(dir, "cargo"), `#!/bin/sh\necho '{"packages":[{"name":"ui"},{"name":"app"},{"name":"gpui_macos"}]}'\n`, { mode: 0o755 });
  const at = lines.findIndex((line) => line.startsWith("crates="));
  assert.ok(at === 0 && lines.length === at + 2);
  const script = lines.slice(at).join("\n").replace("python3 -I scripts/ci/test-runner.py", "printf '%s\\n'");
  const run = (path) => spawnSync("bash", ["-ec", script], { encoding: "utf8", env: { ...process.env, PATH: path, RUNNER_TEMP: dir } });
  const { status, stdout, stderr } = run(`${dir}:${process.env.PATH}`);
  assert.equal(status, 0, stderr);
  const crates = "app,gpui_macos,ui";
  assert.deepEqual(stdout.trim().split("\n"), ["macos", `${dir}/macos.json`, "--crates", crates, "--unify-crates", crates, "--focused-only", "--visual"]);
  writeFileSync(join(dir, "cargo"), "#!/bin/sh\nexit 101\n", { mode: 0o755 });
  assert.notEqual(run(`${dir}:${process.env.PATH}`).status, 0, "a failed crate listing stops the step");
});

test("labeling a pull request land starts CI only while it is a draft, and otherwise leaves its CI run alone", () => {
  const { concurrency, jobs } = workflow("ci.yml");
  const evaluate = (text, github) => new Function("github", `return ${text.replace(/^ci-\$\{\{|\}\}$/g, "")}`)(github);
  const event = (action, name, draft) => ({ event_name: "pull_request", ref: "pull", run_id: "alone", event: { action, label: { name }, pull_request: { draft } } });
  for (const [action, name, draft, runs] of [
    ["labeled", "land", true, true],
    ["labeled", "land", false, false],
    ["labeled", "full-ci", true, true],
    ["labeled", "full-ci", false, true],
    ["labeled", "hold", true, false],
    ["ready_for_review", undefined, false, true],
    ["synchronize", undefined, false, true],
  ]) {
    const github = event(action, name, draft);
    assert.equal(evaluate(jobs.gate.if, github), runs, `${action} ${name} draft=${draft}`);
    assert.equal(evaluate(concurrency.group, github), runs ? "pull" : "alone", `a skipped run never cancels a real one: ${action} ${name} draft=${draft}`);
  }
  const { evaluate: land } = workflow("pr-gate.yml").jobs;
  assert.ok(JSON.parse(land.if.match(/fromJSON\('(\[[^']*\])'\), github\.event\.label\.name/)[1]).includes("land"), "the Land gate reads the label itself");
});

test("Rust CI runs every doctest and test shard on pull requests and pushes, and verifies every shard's report", () => {
  const { "rust-build": build, "rust-tests": shards, "rust-verify": verify } = workflow("ci.yml").jobs;
  const running = (job, text) => {
    const found = job.steps.filter(({ run }) => run?.includes(text));
    assert.equal(found.length, 1, text);
    assert.equal(found[0].if, undefined, text);
    return found[0].run.trim().split("\n").at(-1);
  };
  for (const job of [build, shards, verify]) assert.equal(job.if, "needs.gate.outputs.run == 'true' && needs.gate.outputs.rust == 'true'");
  assert.equal(
    running(build, "test-runner.py linux-build "),
    'python3 -I scripts/ci/test-runner.py linux-build "$RUNNER_TEMP/rust-tests" --crates "$CRATES" --harnesses --visual',
    "the build that packs the tests runs every crate's doctests",
  );
  running(shards, "test-runner.py linux ");
  const { shard } = shards.strategy.matrix;
  assert.deepEqual(Object.keys(shards.strategy.matrix), ["shard"]);
  assert.equal(new Set(shard).size, shard.length);
  const report = shards.steps.find((step) => step.with?.name === "rust-report-${{ matrix.shard }}");
  assert.equal(report.if, undefined);
  assert.equal(report.with.path, "${{ runner.temp }}/linux-${{ matrix.shard }}.json");
  assert.equal(report.with["if-no-files-found"], "error");
  const reports = verify.steps.find(({ uses }) => uses?.startsWith("actions/download-artifact@")).with;
  assert.deepEqual([reports.pattern, reports["merge-multiple"]], ["rust-report-*", true]);
  assert.equal(running(verify, "test-runner.py verify-linux "), 'python3 -I scripts/ci/test-runner.py verify-linux "$RUNNER_TEMP"/reports/linux-*.json');
});

test("the CLI jobs in CI split every check and test file over parallel jobs, each running once per platform", () => {
  const { cli } = workflow("ci.yml").jobs;
  const { inputs, runs } = parse(read(".github/actions/cli/action.yml"));
  assert.equal(inputs.suite.default, "all");
  assert.equal(cli.steps.find(({ uses }) => uses === "./.github/actions/cli").with.suite, "${{ matrix.suite }}");
  const folder = `${ROOT}plugins/cli/ts`;
  const { scripts } = JSON.parse(read("plugins/cli/ts/package.json"));
  const built = 'sh scripts/build.sh --node-headers "$(node -p \'process.execPath.replace(/bin\\/node$/, "include/node")\')"';
  const files = (command) => {
    const argv = command.replace(/^bun run test(?= |$)/, scripts.test).split(" ").map((word) => word.replaceAll('"', ""));
    assert.deepEqual(argv.splice(0, 2), ["bun", "scripts/test-runner.ts"], command);
    return discoverTestFiles(parseRunnerArgs(argv, {}, folder));
  };
  const platforms = {
    "macos-26": { os: "macOS", arch: "ARM64" },
    "ubuntu-24.04": { os: "Linux", arch: "X64" },
    "ubuntu-24.04-arm": { os: "Linux", arch: "ARM64" },
  };
  const ran = (suite, runner) => {
    const steps = runs.steps.filter(({ if: condition = "true" }) =>
      new Function("inputs", "runner", `return ${condition.replaceAll("inputs.setup-only", "inputs.setup")}`)({ setup: "false", suite }, runner));
    const commands = steps.filter(({ name }) => name).flatMap(({ run }) => run.trim().split("\n"));
    const isUnit = (line) => /^bun run test(?: |$)|^bun scripts\/test-runner\.ts /.test(line);
    if (commands.some((line) => /test/.test(line))) assert.ok(commands.includes(built), `${suite} builds the command it tests`);
    return [...commands.filter((line) => line !== built && !isUnit(line)), ...commands.filter(isUnit).flatMap(files)];
  };
  const { include } = cli.strategy.matrix;
  assert.deepEqual([...new Set(include.map(({ runner }) => runner))], Object.keys(platforms));
  for (const [label, runner] of Object.entries(platforms)) {
    const whole = ran("all", runner);
    const split = include.filter((entry) => entry.runner === label).flatMap(({ suite }) => ran(suite, runner));
    assert.deepEqual(split.sort(), whole.sort(), label);
    for (const command of ["bun run typecheck", "bun run typecheck:harness", 'plugins/cli/build.sh "$RUNNER_TEMP/archives"']) assert.ok(whole.includes(command), command);
    assert.equal(whole.includes("bun run test:replay"), runner.os === "macOS");
    assert.equal(whole.includes("bun run test:parity"), runner.os === "macOS");
    assert.equal(whole.includes("bun run test:old-calls"), label === "ubuntu-24.04");
    const elsewhere = globSync(["tests/parity/**/*.test.ts", "tests/old-calls/**/*.test.ts", "tests/m3/replay-corpus.test.ts"], { cwd: folder });
    const every = globSync("tests/**/*.test.ts", { cwd: folder });
    assert.deepEqual(whole.filter((line) => line.startsWith("tests/")).sort(), every.filter((file) => !elsewhere.includes(file)).sort());
  }
});
