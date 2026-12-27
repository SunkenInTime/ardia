import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { requirePackage } from "../lib/packages.cjs";

const YAML = requirePackage("yaml");
const REPO = fileURLToPath(new URL("../../", import.meta.url));
const SCRIPT = join(REPO, "scripts/ci/agent-check-android.sh");
const FETCH = join(REPO, ".github/actions/android-core/fetch.sh");
const CORE = "packages/mobile-core/android/core";
const bash = { skip: process.platform === "win32" && "drives bash scripts" };
const read = (path) => readFileSync(join(REPO, path), "utf8");
const steps = (file, job) => YAML.parse(read(`.github/workflows/${file}`)).jobs[job].steps;

function folder(t, files = {}) {
  const dir = mkdtempSync(join(tmpdir(), "agent-check-android-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  for (const [path, text] of Object.entries(files)) {
    mkdirSync(dirname(join(dir, path)), { recursive: true });
    writeFileSync(join(dir, path), text);
    if (text.startsWith("#!")) chmodSync(join(dir, path), 0o755);
  }
  return dir;
}

const run = (script, args, cwd, env) =>
  spawnSync("bash", ["--norc", script, ...args], { cwd, encoding: "utf8", env: { PATH: process.env.PATH, ...env } });

test("only a command that reaches the Android build asks for the core, also through other scripts", bash, (t) => {
  const cwd = folder(t, {
    "lab/outer.sh": "bash lab/inner.sh\n",
    "lab/inner.sh": "scripts/mobile/build-android-core.sh --abi arm64-v8a\n",
    "lab/loop.sh": "bash lab/loop.sh\n",
    "lab/plain.sh": "node --test a.test.mjs\n",
  });
  for (const [command, wanted] of [
    ["scripts/mobile/build-android-core.sh --host", true],
    ["bash -c 'cd apps/android && ./gradlew test'", true],
    ["python3 -I scripts/agent/film-android --on-runner --api 35", true],
    ["bash lab/outer.sh", true],
    ["cd lab && bash inner.sh", true],
    ["bash -c 'cd lab; ./inner.sh'", true],
    ["cd lab && bash plain.sh", false],
    ["bash lab/loop.sh", false],
    ["bash lab/plain.sh", false],
    ["bash lab/missing.sh", false],
    ["cargo test -p ardia-state", false],
  ]) {
    const names = readFileSync(SCRIPT, "utf8").split("\ncase ")[0];
    const probe = join(cwd, "probe.sh");
    writeFileSync(probe, `${names}\nif names_android; then echo yes; else echo no; fi\n`);
    assert.equal(run(probe, [], cwd, { AGENT_COMMAND: command }).stdout, wanted ? "yes\n" : "no\n", command);
  }
});

test("a restored core stays only when the build script finds it current, and never on the word of ARDIA_MOBILE_PREBUILT", bash, (t) => {
  const checker = (status) => `#!/bin/bash\n[ -z "\${ARDIA_MOBILE_PREBUILT:-}" ] || exit 0\necho "$*" > asked\nexit ${status}\n`;
  for (const [status, kept] of [[0, true], [1, false]]) {
    const cwd = folder(t, { "scripts/mobile/build-android-core.sh": checker(status), [`${CORE}/stamps/kotlin`]: "x", env: "" });
    const result = run(SCRIPT, ["verify"], cwd, { GITHUB_ENV: join(cwd, "env"), ARDIA_MOBILE_PREBUILT: "1" });
    assert.equal(result.status, 0, result.stderr);
    assert.equal(readFileSync(join(cwd, "asked"), "utf8"), "--check --abi arm64-v8a,x86_64 --host\n");
    assert.equal(existsSync(join(cwd, CORE)), kept);
    assert.equal(readFileSync(join(cwd, "env"), "utf8"), "ARDIA_MOBILE_PROFILE=mobile-ci\n");
  }
  const empty = folder(t, { env: "" });
  assert.equal(run(SCRIPT, ["verify"], empty, { GITHUB_ENV: join(empty, "env") }).status, 0);
  assert.equal(readFileSync(join(empty, "env"), "utf8"), "ARDIA_MOBILE_PROFILE=mobile-ci\n", "the command builds with the same profile whether or not a core was found");
});

test("main's copy comes only from a push run of mobile-core.yml", bash, (t) => {
  for (const [supplier, restored] of [
    [".github/workflows/mobile-core.yml push", true],
    [".github/workflows/mobile-core.yml pull_request", false],
    [".github/workflows/agent-check.yml workflow_dispatch", false],
  ]) {
    const cwd = folder(t, {
      "bin/gh": `#!/bin/bash\ncase "$2" in\n  */zip) cat "$COPY" ;;\n  */actions/runs/*) echo "${supplier}" ;;\n  *) echo "11 22" ;;\nesac\n`,
      "copy/stamps/kotlin": "main's",
      [`${CORE}/stamps/kotlin`]: "old",
      out: "",
    });
    const packed = spawnSync("python3", ["-I", "-m", "zipfile", "-c", join(cwd, "copy.zip"), "stamps"], { cwd: join(cwd, "copy"), encoding: "utf8" });
    assert.equal(packed.status, 0, packed.stderr);
    writeFileSync(join(cwd, "bin/timeout"), '#!/bin/bash\nshift\nexec "$@"\n', { mode: 0o755 });
    const result = run(FETCH, [], cwd, { PATH: `${join(cwd, "bin")}:${process.env.PATH}`, COPY: join(cwd, "copy.zip"), GITHUB_REPOSITORY: "o/r", RUNNER_TEMP: cwd, GITHUB_OUTPUT: join(cwd, "out"), ARTIFACT: "key" });
    assert.equal(result.status, 0, result.stderr);
    assert.equal(readFileSync(join(cwd, "out"), "utf8"), restored ? "restored=true\n" : "", supplier);
    assert.equal(readFileSync(join(cwd, CORE, "stamps/kotlin"), "utf8"), restored ? "main's" : "old", supplier);
  }
});

test("the release's key lists the same files as the shared one, and agent runs restore the core but never save it", () => {
  const listed = (text) => [...text.match(/mobile-core-android-prebuilt-arm64-[^\n]*-\$\{\{ hashFiles\(([^)]*)\) \}\}/)[1].matchAll(/'([^']+)'/g)].map(([, file]) => file).sort();
  const shared = listed(read(".github/actions/android-core/action.yml"));
  assert.ok(shared.includes("crates/ardia-mobile/**") && shared.includes("scripts/mobile/build-android-core.sh"));
  assert.deepEqual(listed(read(".github/workflows/android-release.yml")), shared, "the release spells the key out because it can build a commit from before the shared action");
  const spelled = readdirSync(join(REPO, ".github/workflows")).filter((file) => read(`.github/workflows/${file}`).includes("mobile-core-android-prebuilt-arm64-"));
  assert.deepEqual(spelled, ["android-release.yml"], "the others take it from .github/actions/android-core");
  const main = steps("mobile-core.yml", "android").find(({ id }) => id === "prebuilt");
  assert.equal(main.uses, "./.github/actions/android-core");
  assert.equal(main.with.fallback_artifact, undefined, "it trusts the key, so it takes only the cache");
  const build = steps("mobile-core.yml", "android").find(({ run: script }) => script?.includes("build-android-core.sh"));
  assert.equal(build.env.CORE_ABIS, "${{ github.event_name == 'push' && github.ref == 'refs/heads/main' && 'arm64-v8a,x86_64' || 'arm64-v8a' }}", "only main, which saves the core, also builds it for the emulator");
  assert.match(build.run, /build-android-core\.sh --abi "\$CORE_ABIS" --host --profile mobile-ci /, "one call builds everything: a second one marks the first one's parts as outdated");
  const copy = steps("mobile-core.yml", "android").find(({ uses, with: given }) => uses?.startsWith("actions/upload-artifact@") && given.path === CORE);
  assert.equal(copy["continue-on-error"], true, "a copy that can't be uploaded never keeps the app and its bindings from being tested");
  const agent = steps("agent-check.yml", "run");
  const at = (found) => agent.findIndex(found);
  const restore = at(({ id }) => id === "android-core");
  assert.equal(agent[restore].uses, "./.agent-check-tools/.github/actions/android-core", "main's copy of the action");
  assert.equal(agent.find(({ id }) => id === "android").if, "runner.os == 'Linux' && runner.arch == 'X64'", "main builds the core's host library for x64");
  assert.equal(agent[restore + 1].run, ".agent-check-tools/scripts/ci/agent-check-android.sh verify", "nothing runs between the restore and its check");
  assert.equal(agent[restore + 1].if, agent[restore].if);
  assert.equal(agent[restore + 1]["continue-on-error"], undefined);
  assert.ok(at(({ name }) => name === "Toolchain") < restore && restore < at(({ id }) => id === "command"));
});
