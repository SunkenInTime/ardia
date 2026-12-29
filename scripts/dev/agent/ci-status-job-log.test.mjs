import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import test from "node:test";
import { ciStatus, fixture, writeJson } from "./ci-status-fixtures.mjs";

const COLOURED = "\uFEFF2026-12-28T16:52:06Z \x1b[36;1mcargo test\x1b[0m\r\n2026-12-28T16:52:07Z \x1b[1;31merror\x1b[0m: café broke\r\n\r\nlast line\n";
const PLAIN = "2026-12-28T16:52:06Z cargo test\n2026-12-28T16:52:07Z error: café broke\n\nlast line\n";

function jobs(t) {
  const made = fixture(t);
  const log = (id, content) => writeFileSync(join(made.dir, `job-${id}.log`), content);
  const job = (id, status, conclusion) => writeJson(join(made.dir, `job-${id}.json`), { id, run_id: 900, status, conclusion });
  const refused = (args, extra) => {
    const result = made.run(args, extra);
    assert.equal(result.status, 2, result.stderr);
    assert.equal(result.stdout, "", "nothing that could pass for the log");
    assert.doesNotMatch(result.stderr, /Traceback/);
    return result.stderr;
  };
  return { ...made, log, job, refused };
}

test("a job log with colour codes arrives whole, as plain text, with one call and no poller", (t) => {
  const { log, run, calls, env } = jobs(t);
  log(41, COLOURED);
  const result = run(["--job-log", "41"]);
  assert.equal(result.status, 0, result.stderr);
  assert.equal(result.stdout, PLAIN);
  assert.equal(result.stderr, "");
  assert.deepEqual(calls(), ["api --allow-escape-sequences repos/example/repo/actions/jobs/41/logs -i"]);
  assert.ok(!existsSync(env.AC_CI_CACHE));
});

test("a job's URL names its repository", (t) => {
  const { log, run, calls } = jobs(t);
  log(42, "plain\n");
  for (const url of ["https://github.com/other/repo/actions/runs/900/job/42", "https://github.com/other/repo/actions/runs/900/job/42?pr=7#step:3:1"]) {
    assert.equal(run(["--job-log", url]).stdout, "plain\n");
    assert.match(calls().at(-1), /repos\/other\/repo\/actions\/jobs\/42\/logs/);
  }
});

test("control codes a pull request puts in its log never reach the terminal", (t) => {
  const { log, run } = jobs(t);
  log(43, Buffer.concat([Buffer.from("a\x1b]0;title\x07b\x1b]8;;https://x.invalid\x1b\\link\x1b[2J\x1b(B\x9b\tend\b\n"), Buffer.from([0xff, 0x0a])]));
  assert.equal(run(["--job-log", "43"]).stdout, "ablink\tend\n\uFFFD\n");
});

test("a missing log says why, and stdout stays empty", (t) => {
  const { job, refused } = jobs(t);
  job(51, "in_progress", null);
  job(52, "completed", "skipped");
  job(53, "completed", "failure");
  assert.match(refused(["--job-log", "51"]), /no log for job 51: it is in_progress, .* wait with scripts\/dev\/agent\/ci-status --run 900 --wait/);
  assert.match(refused(["--job-log", "https://github.com/other/repo/actions/runs/900/job/51"]), /wait with AC_CI_REPO=other\/repo scripts\/dev\/agent\/ci-status --run 900 --wait/);
  assert.match(refused(["--job-log", "52"]), /no log for job 52: it was skipped/);
  assert.match(refused(["--job-log", "53"]), /no log for job 53: it finished \(failure\), but GitHub has no log/);
  assert.match(refused(["--job-log", "54"]), /no log for job 54: example\/repo has no such job; the job ids of a run/);
});

test("a spent limit, an empty log, a slow GitHub and a wrong argument are errors too", (t) => {
  const { log, calls, refused } = jobs(t);
  log(61, "");
  log(62, "text\n");
  assert.match(refused(["--job-log", "61"]), /no log for job 61: GitHub answered with an empty log/);
  assert.match(refused(["--job-log", "62"], { FAKE_GH_SPENT_UNTIL: "99999999999" }), /no log for job 62: gh: API rate limit exceeded/);
  assert.equal(calls().length, 2, "a spent limit isn't asked again");
  assert.match(refused(["--job-log", "62", "--deadline", "0.2"], { FAKE_GH_SLOW: "3" }), /no log for job 62: GitHub didn't send it within 0\.2s/);
  assert.match(refused(["--job-log", "https://example.invalid/42"]), /neither a job id nor the URL of a job/);
});

test("a gh that fails without a word is still a failure", (t) => {
  const { log, refused } = jobs(t);
  log(63, "text\n");
  assert.match(refused(["--job-log", "63"], { FAKE_GH_SILENT: "1" }), /no log for job 63: gh failed without saying why/);
});

test("--deadline covers the question why there is no log, too", (t) => {
  const { job, refused, calls } = jobs(t);
  job(55, "completed", "failure");
  const started = Date.now();
  assert.match(refused(["--job-log", "55", "--deadline", "2"], { FAKE_GH_JOB_SLOW: "15" }), /no log for job 55: gh: HTTP 404; asked about the job: .* timed out after [01]\.\d+ seconds/);
  assert.ok(Date.now() - started < 10_000, "a fresh 20 seconds would have waited for the answer");
  assert.equal(calls().length, 2);
});

test("a URL can't lead gh to another address than a job's", (t) => {
  const { log, refused, calls } = jobs(t);
  log(42, "text\n");
  for (const repo of ["../..", "other/..", "./repo", "other%2Fx/repo", "other?x=/repo", "other/re#po", "a/b/c", "other/"]) {
    assert.match(refused(["--job-log", `https://github.com/${repo}/actions/runs/900/job/42`]), /neither a job id nor the URL of a job/, repo);
  }
  assert.match(refused(["--job-log", "\u0664\u0662"]), /neither a job id/);
  assert.deepEqual(calls(), []);
});

test("a reader that stops early leaves no error behind", (t) => {
  const { env, log } = jobs(t);
  log(71, "line\n".repeat(200_000));
  const result = spawnSync("bash", ["-c", `"${ciStatus}" --job-log 71 | head -n 1`], { env, encoding: "utf8", timeout: 60_000 });
  assert.equal(result.stdout, "line\n");
  assert.equal(result.stderr, "");
});
