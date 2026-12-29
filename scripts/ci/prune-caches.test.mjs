import test from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, mkdtempSync, readdirSync, readFileSync, symlinkSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { cachesNeedingPullState, GB, matchesPrefix, openCachedPulls, parse, plan, pullNumberOf, sweep } from "./prune-caches.mjs";
import { requirePackage } from "../lib/packages.cjs";

const YAML = requirePackage("yaml");

const cache = (id, key, ref, createdAt) => ({ id, key, ref, size: 100, createdAt });
const MAIN = "refs/heads/main";
const REPO = fileURLToPath(new URL("../../", import.meta.url));
const FREE_CACHE_GB = 10;
const read = (path) => readFileSync(join(REPO, path), "utf8").replace(/\r\n/g, "\n");
const cachesWorkflow = read(".github/workflows/maintenance.yml");
const maintenance = YAML.parse(cachesWorkflow);
const cachesOptions = () => {
  const command = maintenance.jobs.prune.steps.find((step) => step.run?.startsWith("node prune-caches.mjs")).run;
  return parse(command.slice(command.indexOf("--max-total-gb")).split(/\s+/), {});
};

test("a pull request ref names its number; a branch names none", () => {
  assert.equal(pullNumberOf("refs/pull/1116/merge"), 1116);
  assert.equal(pullNumberOf(MAIN), null);
  assert.equal(pullNumberOf("refs/pull/7/head"), null);
});

test("PR lookups skip branches, deduplicate merge refs and paginate only above 20 distinct pulls", () => {
  const caches = [{ ref: MAIN }];
  assert.deepEqual(openCachedPulls("o/r", caches, assert.fail), []);
  const calls = [];
  const lookup = (args) => {
    assert.equal(args[1].startsWith("repos/o/r/pulls/"), true);
    calls.push(args[1]);
    return args[1].endsWith("/1") ? "open\n" : "closed\n";
  };
  const pull = (number) => ({ ref: `refs/pull/${number}/merge` });
  caches.push(pull(1), pull(1), pull(2));
  assert.deepEqual(openCachedPulls("o/r", caches, lookup), [1]);
  assert.deepEqual(calls, ["repos/o/r/pulls/1", "repos/o/r/pulls/2"]);
  assert.throws(() => openCachedPulls("o/r", caches, () => ""), /unexpected state/);
  calls.length = 0;
  for (let number = 3; number <= 20; number++) caches.push(pull(number));
  assert.deepEqual(openCachedPulls("o/r", caches, lookup), [1]);
  assert.equal(calls.length, 20);
  assert.deepEqual(openCachedPulls("o/r", [...caches, pull(21)], (args) => {
    assert.deepEqual(args, ["api", "--paginate", "repos/o/r/pulls?state=open&per_page=100", "--jq", ".[].number"]);
    return "1\n21\n";
  }), [1, 21]);
});

test("PR state is read only for caches no prefix rule already deletes, and the plan stays the same", () => {
  const rules = { newestOnly: [], mainOnly: ["node-cache-"], dropPrefixes: ["pods-"] };
  const caches = [
    cache(1, "node-cache-a", "refs/pull/1/merge", "2026-12-01"),
    cache(2, "pods-a", "refs/pull/2/merge", "2026-12-02"),
    cache(3, "turbo-a", "refs/pull/3/merge", "2026-12-03"),
    cache(4, "turbo-b", "refs/pull/4/merge", "2026-12-04"),
    cache(5, "node-cache-b", MAIN, "2026-12-05"),
  ];
  const calls = [];
  const openPulls = openCachedPulls("o/r", cachesNeedingPullState(caches, rules), (args) => {
    calls.push(args[1]);
    return args[1].endsWith("/4") ? "open" : "closed";
  });
  assert.deepEqual(calls, ["repos/o/r/pulls/3", "repos/o/r/pulls/4"]);
  const doomed = plan({ ...rules, caches, openPulls });
  assert.deepEqual(doomed.map((item) => item.id), [1, 2, 3]);
  assert.deepEqual(doomed.map((item) => item.id), plan({ ...rules, caches, openPulls: [1, 2, 4] }).map((item) => item.id));
  assert.match(doomed[0].why, /only refs\/heads\/main keeps node-cache- caches/);
  assert.match(doomed[2].why, /#3 is closed/);
});

test("the caches of closed pull requests go; those of open ones and of branches stay", () => {
  const caches = [
    cache(1, "node-cache-Windows-x64-pnpm-aa", "refs/pull/10/merge", "2026-11-01T00:00:00Z"),
    cache(2, "node-cache-Windows-x64-pnpm-aa", "refs/pull/11/merge", "2026-11-02T00:00:00Z"),
    cache(3, "node-cache-Windows-x64-pnpm-aa", MAIN, "2026-11-03T00:00:00Z"),
  ];
  const doomed = plan({ caches, openPulls: [11], newestOnly: [] });
  assert.deepEqual(doomed.map((item) => item.id), [1]);
  assert.match(doomed[0].why, /#10 is closed/);
});

test("a newest-only prefix keeps its newest cache and nothing of another prefix is touched", () => {
  const caches = [
    cache(1, "xcode-cas-release-27A-2026-11-aaa", MAIN, "2026-11-01T00:00:00Z"),
    cache(2, "xcode-cas-release-27A-2026-11-bbb", MAIN, "2026-11-05T00:00:00Z"),
    cache(3, "xcode-cas-release-27A-2026-11-ccc", MAIN, "2026-11-03T00:00:00Z"),
    cache(4, "pods-abc", MAIN, "2026-10-01T00:00:00Z"),
    cache(5, "pods-def", MAIN, "2026-10-02T00:00:00Z"),
  ];
  const doomed = plan({ caches, openPulls: [], newestOnly: ["xcode-cas-release-"] });
  assert.deepEqual(doomed.map((item) => item.id).sort(), [1, 3]);
});

test("the newest cache is chosen among those that survive the closed pull requests", () => {
  const caches = [
    cache(1, "swiftpm-xcode-27.1-aaa", MAIN, "2026-11-01T00:00:00Z"),
    cache(2, "swiftpm-xcode-27.1-bbb", "refs/pull/9/merge", "2026-11-09T00:00:00Z"),
  ];
  const doomed = plan({ caches, openPulls: [], newestOnly: ["swiftpm-xcode-"] });
  assert.deepEqual(doomed.map((item) => item.id), [2]);
});

test("nothing is listed twice", () => {
  const caches = [
    cache(1, "turbo-aaa", "refs/pull/9/merge", "2026-11-01T00:00:00Z"),
    cache(2, "turbo-bbb", MAIN, "2026-11-02T00:00:00Z"),
    cache(3, "turbo-ccc", MAIN, "2026-11-03T00:00:00Z"),
  ];
  const doomed = plan({ caches, openPulls: [], newestOnly: ["turbo-", "turbo-"] });
  assert.deepEqual(doomed.map((item) => item.id).sort(), [1, 2]);
});

test("each branch keeps its own newest cache, since main cannot restore a branch's", () => {
  const caches = [
    cache(1, "xcode-cas-release-27A-2026-11-aaa", MAIN, "2026-11-01T00:00:00Z"),
    cache(2, "xcode-cas-release-27A-2026-11-bbb", MAIN, "2026-11-02T00:00:00Z"),
    cache(3, "xcode-cas-release-27A-2026-11-ccc", "refs/heads/release-dry-run", "2026-11-05T00:00:00Z"),
  ];
  const doomed = plan({ caches, openPulls: [], newestOnly: ["xcode-cas-release-"] });
  assert.deepEqual(doomed.map((item) => item.id), [1]);
});

test("a main-only prefix deletes its caches outside main, open pull requests included, and leaves main's to newest-only", () => {
  const caches = [
    cache(1, "gradle-phone-aaa", "refs/pull/12/merge", "2026-11-01T00:00:00Z"),
    cache(2, "gradle-phone-bbb", "refs/heads/feature", "2026-11-02T00:00:00Z"),
    cache(3, "gradle-phone-ccc", MAIN, "2026-11-03T00:00:00Z"),
    cache(4, "gradle-phone-ddd", MAIN, "2026-11-04T00:00:00Z"),
    cache(5, "turbo-aaa", "refs/pull/12/merge", "2026-11-05T00:00:00Z"),
  ];
  const doomed = plan({ caches, openPulls: [12], newestOnly: ["gradle-phone-"], mainOnly: ["gradle-phone-"] });
  assert.deepEqual(doomed.map((item) => item.id).sort(), [1, 2, 3]);
  assert.match(doomed.find((item) => item.id === 1).why, /only refs\/heads\/main keeps gradle-phone- caches/);
});

test("--main-only needs a key prefix", () => {
  const script = fileURLToPath(new URL("./prune-caches.mjs", import.meta.url));
  assert.throws(() => execFileSync(process.execPath, [script, "--main-only"], { stdio: "pipe" }), /--main-only takes a key prefix/);
});

test("an option that takes a value refuses a missing one or the next flag", () => {
  for (const flag of ["--repo", "--newest-only", "--main-only", "--prefer-main", "--drop-prefix"]) {
    assert.throws(() => parse([flag], {}), new RegExp(`${flag} takes`), `${flag} at the end`);
    assert.throws(() => parse([flag, "--dry-run"], {}), new RegExp(`${flag} takes`), `${flag} before --dry-run`);
    assert.throws(() => parse([flag, "-h"], {}), new RegExp(`${flag} takes`), `${flag} before -h`);
  }
  const options = parse(["--main-only", "gradle-phone-", "--dry-run", "--drop-prefix", "ardia-test-tsx-1-of-8-", "--repo", "o/r"], {});
  assert.deepEqual(
    { mainOnly: options.mainOnly, dropPrefixes: options.dropPrefixes, dryRun: options.dryRun, repo: options.repo },
    { mainOnly: ["gradle-phone-"], dropPrefixes: ["ardia-test-tsx-1-of-8-"], dryRun: true, repo: "o/r" },
  );
});

test("a drop prefix deletes its caches on every branch and leaves keys that only share a stem", () => {
  const caches = [
    cache(1, "ardia-test-tsx-1-of-8-aaa-1", MAIN, "2026-11-01T00:00:00Z"),
    cache(2, "ardia-test-tsx-8-of-8-aaa-2", "refs/pull/12/merge", "2026-11-02T00:00:00Z"),
    cache(3, "ardia-test-tsx-1-of-3-aaa-sha", MAIN, "2026-11-03T00:00:00Z"),
    cache(4, "ardia-test-tsx-3-of-3-aaa-sha", "refs/heads/feature", "2026-11-04T00:00:00Z"),
    cache(5, "ardia-test-tsx-1-of-6-aaa-sha", MAIN, "2026-11-05T00:00:00Z"),
    cache(6, "ardia-test-tsx-6-of-6-aaa-sha", "refs/heads/feature", "2026-11-06T00:00:00Z"),
  ];
  const dropPrefixes = [8, 3].flatMap((total) => Array.from({ length: total }, (_, index) => `ardia-test-tsx-${index + 1}-of-${total}-`));
  const doomed = plan({ caches, openPulls: [12], newestOnly: [], dropPrefixes });
  assert.deepEqual(doomed.map((item) => item.id).sort(), [1, 2, 3, 4]);
  for (const item of doomed) assert.match(item.why, /no workflow makes ardia-test-tsx-\d-of-[38]- caches any more/);
});

test("a cache that is already gone counts as freed, and one failed delete does not stop the rest", () => {
  const doomed = [cache(1, "a", MAIN, "x"), cache(2, "b", MAIN, "x"), cache(3, "c", MAIN, "x"), cache(4, "d", MAIN, "x")];
  const tried = [];
  const outcome = sweep(doomed, (entry) => {
    tried.push(entry.id);
    if (entry.id === 2) throw Object.assign(new Error("Command failed"), { stderr: "gh: Not Found (HTTP 404)" });
    if (entry.id === 3) throw Object.assign(new Error("Command failed"), { stderr: "gh: Server Error (HTTP 502)" });
  });
  assert.deepEqual(tried, [1, 2, 3, 4]);
  assert.deepEqual(outcome.deleted.map((entry) => entry.id), [1, 4]);
  assert.deepEqual(outcome.gone.map((entry) => entry.id), [2]);
  assert.deepEqual(outcome.failed.map((entry) => [entry.id, entry.error]), [[3, "gh: Server Error (HTTP 502)"]]);
});

test("the script still runs when it is started through a symlinked path", () => {
  const link = join(mkdtempSync(join(tmpdir(), "prune-caches-")), "prune.mjs");
  symlinkSync(fileURLToPath(new URL("./prune-caches.mjs", import.meta.url)), link);
  assert.match(execFileSync(process.execPath, [link, "--help"], { encoding: "utf8" }), /Frees GitHub Actions cache space/);
});

test("over --max-total-gb, the least recently used caches go until the rest fit, and nothing goes under it", () => {
  const sized = (id, size, lastAccessedAt) => ({ ...cache(id, `k-${id}`, MAIN, "2026-12-01T00:00:00Z"), size, lastAccessedAt });
  const caches = [sized(1, 4 * GB, "2026-12-11T05:00:00Z"), sized(2, 3 * GB, "2026-12-11T01:00:00Z"), sized(3, 2 * GB, "2026-12-11T03:00:00Z"), sized(4, 2 * GB, "2026-12-11T07:00:00Z")];
  const doomed = plan({ caches, openPulls: [], newestOnly: [], maxTotalBytes: 6 * GB });
  assert.deepEqual(doomed.map((item) => item.id), [2, 3]);
  assert.match(doomed[0].why, /least recently used while caches exceed 6 GB/);
  assert.deepEqual(plan({ caches, openPulls: [], newestOnly: [], maxTotalBytes: 11 * GB }), []);
  assert.deepEqual(plan({ caches, openPulls: [], newestOnly: [] }), [], "no budget, no eviction");
});

test("budget eviction counts only what the other rules keep and falls back to creation time", () => {
  const caches = [
    { ...cache(1, "turbo-aaa", MAIN, "2026-12-01T00:00:00Z"), size: 5 * GB },
    { ...cache(2, "turbo-bbb", MAIN, "2026-12-02T00:00:00Z"), size: 5 * GB },
    { ...cache(3, "pods-aaa", MAIN, "2026-12-03T00:00:00Z"), size: 3 * GB },
    { ...cache(4, "pods-bbb", MAIN, "2026-12-04T00:00:00Z"), size: 3 * GB },
  ];
  const doomed = plan({ caches, openPulls: [], newestOnly: ["turbo-"], maxTotalBytes: 9 * GB });
  assert.deepEqual(doomed.map((item) => item.id), [1, 2]);
});

test("budget eviction takes other branches' caches before main's, which every branch restores", () => {
  const caches = [
    { ...cache(1, "gpui-linux-v3-main", MAIN, "2026-12-01T00:00:00Z"), size: 4 * GB, lastAccessedAt: "2026-12-11T01:00:00Z" },
    { ...cache(2, "gpui-linux-v3-pr", "refs/pull/12/merge", "2026-12-02T00:00:00Z"), size: 4 * GB, lastAccessedAt: "2026-12-11T07:00:00Z" },
    { ...cache(3, "turbo-main", MAIN, "2026-12-03T00:00:00Z"), size: 4 * GB, lastAccessedAt: "2026-12-11T05:00:00Z" },
  ];
  assert.deepEqual(plan({ caches, openPulls: [12], newestOnly: [], maxTotalBytes: 8 * GB }).map((item) => item.id), [2]);
  assert.deepEqual(plan({ caches, openPulls: [12], newestOnly: [], maxTotalBytes: 4 * GB }).map((item) => item.id), [2, 1]);
});

test("--max-total-gb takes a positive number of GB", () => {
  assert.equal(parse(["--max-total-gb", "9"], {}).maxTotalBytes, 9 * GB);
  assert.equal(parse(["--max-total-gb", "9.5"], {}).maxTotalBytes, 9.5 * GB);
  assert.equal(parse([], {}).maxTotalBytes, Infinity);
  for (const bad of ["0", "-1", "ten", "9GB"]) assert.throws(() => parse(["--max-total-gb", bad], {}), /--max-total-gb takes a positive number of GB/, bad);
});

test("the 7.5 GB ceiling leaves space for a repeat of a large GitHub-hosted cache save", () => {
  const options = cachesOptions();
  assert.equal(options.maxTotalBytes, 7.5 * GB);
  const keys = ["workspace-macOS-ARM64-tests", "workspace-Windows-X64-tests", "workspace-Linux-X64-tests", "ordinary"];
  const caches = keys.map((key, i) => ({ ...cache(i, key, MAIN, String(i)), size: [2.605, 2.3, 2.3, 0.2][i] * GB }));
  assert.deepEqual(plan({ ...options, caches, openPulls: [] }).map((item) => item.id), [3]);
  caches.forEach((item) => { item.size = 1.875 * GB; });
  assert.deepEqual(plan({ ...options, caches, openPulls: [] }), []);
});

test("the Caches workflow prunes on a schedule at least every 15 minutes without firing no-op main push runs", () => {
  const crons = maintenance.on.schedule.map(({ cron }) => cron).filter((cron) => maintenance.jobs.prune.if.includes(cron));
  assert.equal(crons.length, 1);
  assert.deepEqual(maintenance.on.push.branches, ["film-windows/**"]);
  const [minute, hour, ...rest] = crons[0].split(/\s+/);
  assert.deepEqual([hour, ...rest], ["*", "*", "*", "*"], "it runs every hour of every day");
  const step = /^\*\/(\d+)$/.exec(minute);
  const minutes = step
    ? Array.from({ length: Math.ceil(60 / Number(step[1])) }, (_, index) => index * Number(step[1])).filter((value) => value < 60)
    : minute.split(",").map(Number).sort((one, other) => one - other);
  assert.ok(minutes.length > 0 && minutes.every((value) => Number.isInteger(value) && value >= 0 && value < 60), `${minute} lists minutes`);
  const gaps = minutes.map((value, index) => (index ? value - minutes[index - 1] : value + 60 - minutes.at(-1)));
  assert.ok(Math.max(...gaps) <= 15, `the longest gap between prunes is ${Math.max(...gaps)} minutes`);
});

test("workspace cache preference retains main builds when releasing storage", () => {
  const caches = ["workspace-Linux-X64-tests", "older-key"].map((key, index) => ({
    ...cache(index, key, MAIN, String(index)), size: 4 * GB,
  }));
  assert.deepEqual(plan({ ...cachesOptions(), caches, openPulls: [] }).map(({ id }) => id), [1]);
});
