import assert from "node:assert/strict";
import { readdirSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { read, root } from "../../../scripts/lib/gpui-source.mjs";
import { STUCK } from "../../../scripts/lib/stuck.mjs";

const folder = "scripts/ci";
const shortWaits = [
  /\btimeout["']?\s*:\s*(?!STUCK\s*(?:[,})]|$))\S/g,
  /(?<!\\)\$\{?SECONDS\}? +-[gl][et] +\d/g,
  /\(\( *SECONDS *[<>]=? *\d/g,
  /\bfor +_ +in +\$\(seq\b/g,
];
const timedRead = /\bread\b[^\n;|&]* -\w*t *\d/g;
const retriedRead = /\b(?:until|while +!) +(?:IFS=\S* +)?(?=read\b(?:[^\n;|&]|<&)*;\s*do\s+(?!(?:exit|return|break)\b))/g;
const offenders = (source) => {
  const retried = new Set([...source.matchAll(retriedRead)].map((found) => found.index + found[0].length));
  const found = [...shortWaits.flatMap((pattern) => [...source.matchAll(pattern)]), ...[...source.matchAll(timedRead)].filter(({ index }) => !retried.has(index))];
  return found.map(({ index }) => source.slice(0, index).split("\n").length).sort((a, b) => a - b);
};

test("a CI script test only gives up when it is stuck, never because the computer is busy (#18745)", () => {
  const files = readdirSync(join(root, folder)).filter((name) => name.endsWith(".test.mjs"));
  assert.ok(files.includes("workflow-paths.test.mjs"), `${folder} moved: point this check at it`);
  const found = files.flatMap((name) => offenders(read(`${folder}/${name}`)).map((line) => `${folder}/${name}:${line}`));
  assert.deepEqual(found, [], "give a spawned script timeout: STUCK, and let a stand-in wait for its marker for as long as the test's folder exists");
});

test("the stuck limit is longer than any wait a script under test ends by itself, and shorter than a test file may take", () => {
  assert.ok(STUCK > 120_000, "linux-sticky.sh gives up on an unmount after 120 s and says so");
  const minutes = Number(read("scripts/ci/select-root-tests.mjs").match(/FILE_TIMEOUT_MS = (\d+) \* 60_000/)?.[1]);
  assert.ok(STUCK < minutes * 60_000, "or the whole file is stopped before the test can say what hangs");
});

test("the CI script wait rule rejects short limits and allows waits for an event", () => {
  for (const bad of [
    'spawnSync("bash", args, { timeout: 10000 })',
    "encoding: \"utf8\", timeout: 5_000,",
    "timeout: limit,",
    'until [[ -f "$RUNNER_TEMP/upload" || $SECONDS -ge 5 ]]; do sleep 0.05; done',
    "(( SECONDS < 10 )) || exit 99",
    "for _ in $(seq 200); do",
    "read -r -t 10 result <&3 || exit 1",
    "read -r -t 1 result || exit 7",
    "read -rt 1 result || exit 7",
    "while read -r -t 1 line; do echo \"$line\"; done",
    "timeout:  10000",
    "timeout : 10000",
    "timeout:\n  10000",
    '"timeout": 10000',
    "timeout: (5000),",
    'timeout: "5000",',
    "timeout: STUCK / 1000,",
    "timeout: STUCK_SOON,",
    "until read -r -t 1 result || exit 7; do :; done",
    "until read -r -t 1 result; do exit 7; done",
    "while ! read -r -t 1 result; do break; done",
  ]) assert.deepEqual(offenders(`\n${bad}`), [2], bad);
  for (const good of [
    'spawnSync("bash", args, { timeout: STUCK })',
    'until [[ -f "$RUNNER_TEMP/upload" ]]; do [[ -d "$RUNNER_TEMP" ]] || exit 1; sleep 0.05; done',
    'until read -r -t 1 result <&3; do [[ -d "$RUNNER_TEMP" ]] || exit 1; done',
    "assert.match(step.run, /\\$SECONDS -ge 300/, id);",
    "sleep() { SECONDS=1000; }",
    "timeout:\n  STUCK,",
    "{ timeout: STUCK }",
    "{\n  timeout: STUCK\n}",
    'while ! IFS= read -r -t 1 result <&3; do [[ -d "$RUNNER_TEMP" ]] || exit 1; done',
    "for line in $(seq 300); do echo \"$line\"; done",
    "timeout() { return 1; }",
    'step["timeout-minutes"]',
  ]) assert.deepEqual(offenders(good), [], good);
});
