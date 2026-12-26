import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { requirePackage } from "../lib/packages.cjs";

const YAML = requirePackage("yaml");
const WORKFLOWS = fileURLToPath(new URL("../../.github/workflows/", import.meta.url));
const lists = (step) => /ArtifactService\/ListArtifacts/.test(step.with?.script ?? "");
const waiting = readdirSync(WORKFLOWS).filter((name) => /\.ya?ml$/.test(name)).flatMap((name) => {
  const { jobs = {} } = YAML.parse(readFileSync(join(WORKFLOWS, name), "utf8"), { maxAliasCount: -1 });
  return Object.entries(jobs).filter(([, job]) => job.steps?.some(lists)).map(([id, job]) => ({ id: `${name} ${id}`, steps: job.steps }));
});

const START = Date.parse("2026-12-26T10:00:00Z");
const CLAIMS = Buffer.from(JSON.stringify({ scp: "Actions.Results:run:job" })).toString("base64url");
const FAILED = "build-failed-1";

const play = async (steps, listing) => {
  const outcomes = {};
  const ran = [];
  let now = START;
  let looks = 0;
  let failure = "";
  const list = () => listing(looks++)?.map((name) => ({ name, created_at: "2026-12-26T10:00:00Z" }));
  const fetch = async () => {
    const artifacts = list();
    return artifacts ? { ok: true, json: async () => ({ artifacts }) } : { ok: false, status: 503 };
  };
  for (const step of steps.slice(steps.findIndex(lists))) {
    if (!lists(step) && !step.uses?.startsWith("actions/download-artifact@")) break;
    const met = new Function("steps", "env", `return Boolean(${String(step.if ?? true).replace(/steps\.([\w-]+)/g, 'steps["$1"]')});`)(outcomes, { PACKAGE_BUILD: "true" });
    if (failure || !met) continue;
    let problem = "";
    if (lists(step)) {
      const env = { ACTIONS_RUNTIME_TOKEN: `h.${CLAIMS}.s`, ACTIONS_RESULTS_URL: "https://results.test/", ...step.env, BUILT_SINCE: "2026-12-26T09:59:00Z", BUILD_FAILED: FAILED };
      const run = new Function("process", "core", "fetch", "setTimeout", "Date", `return (async () => {${step.with.script}})();`);
      await run({ env }, { info() {}, setFailed: (message) => { problem = message; } }, fetch, (resolve, ms) => { now += ms; resolve(); }, { now: () => now, parse: Date.parse });
    } else if (!list().some(({ name }) => name === step.with.name)) problem = "Artifact not found";
    ran.push(`${lists(step) ? "wait" : "download"} ${problem ? "failed" : "ok"}`);
    if (step.id) outcomes[step.id] = { outcome: problem ? "failure" : "success" };
    if (!step["continue-on-error"]) failure = problem;
  }
  return { ran, failure, looks, seconds: (now - START) / 1000 };
};

test("every job that waits for another job's artifact gets a second download", async () => {
  assert.deepEqual(waiting.map(({ id }) => id).sort(), [
    "linux.yml gpui-install", "linux.yml gpui-reauth", "linux.yml gpui-verify", "linux.yml gpui-verify-arm64",
    "windows.yml gpui-arm64", "windows.yml gpui-arm64-update", "windows.yml gpui-x64", "windows.yml gpui-x64-smoke", "windows.yml gpui-x64-update",
  ]);
  for (const { id, steps } of waiting) {
    const [wait, first, again, second, next] = steps.slice(steps.findIndex(lists));
    const bins = wait.env.BINS;
    const { WAIT_MINUTES, LOOKS, ...same } = wait.env;
    assert.deepEqual([LOOKS, again.env], ["1", { ...same, WAIT_MINUTES: "2", LOOKS: "5" }], `${id} looks for the same artifact again`);
    assert.equal(again.with.script, wait.with.script, id);
    assert.deepEqual([first.with.name, second.with], [bins, first.with], `${id} downloads the same artifact into the same folder`);
    assert.deepEqual([first.uses, first["continue-on-error"], second["continue-on-error"]], [second.uses, true, undefined], id);
    assert.ok(Number(WAIT_MINUTES) > Number(again.env.WAIT_MINUTES), id);
    assert.match(next.run, /linux-bins\.tar\.zst|ardia_app_host\.dll\.zst/, `${id} unpacks only after the last download`);

    const usual = await play(steps, () => [bins]);
    assert.deepEqual([usual.ran, usual.failure, usual.seconds], [["wait ok", "download ok"], "", 0], `${id} spends nothing when the first download works`);

    const missed = await play(steps, (look) => (look === 1 ? [] : [bins]));
    assert.deepEqual([missed.ran, missed.failure], [["wait ok", "download failed", "wait ok", "download ok"], ""], `${id} survives a list that misses the artifact once`);
    assert.equal(missed.seconds, 8, "five looks in a row, two seconds apart");

    const unsteady = await play(steps, (look) => ([1, 4, 7].includes(look) ? [] : [bins]));
    assert.deepEqual([unsteady.failure, unsteady.looks], ["", 14], `${id} starts counting again after every miss`);

    const refused = await play(steps, (look) => (look === 1 ? [] : look === 6 ? null : [bins]));
    assert.deepEqual([refused.failure, refused.looks], ["", 13], `${id} starts counting again after a listing that failed`);

    const gone = await play(steps, (look) => (look === 0 ? [bins] : []));
    assert.deepEqual(gone.ran, ["wait ok", "download failed", "wait failed"], `${id} doesn't pass without the artifact`);
    assert.match(gone.failure, /didn't arrive in 2 minutes/);
    assert.equal(gone.seconds, 120, id);

    const late = await play(steps, (look) => ([1, 7].includes(look) ? [] : [bins]));
    assert.deepEqual([late.ran.at(-1), late.failure], ["download failed", "Artifact not found"], `${id} fails when the second download fails too`);

    const broken = await play(steps, (look) => (look === 0 ? [bins] : look === 1 ? [] : [bins, FAILED]));
    assert.match(broken.failure, /build failed/, `${id} stops when the build failed meanwhile`);
  }
});
