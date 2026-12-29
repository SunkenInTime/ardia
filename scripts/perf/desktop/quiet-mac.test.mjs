import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { cpuSeconds, readings, roundText, waitText, waitUntilStill } from "./quiet-mac.mjs";

const watch = async (busy, options = {}) => {
  let at = 0, total = 100;
  const sample = () => ({ 7: total });
  const pause = async (seconds) => {
    for (let k = 0; k < seconds; k++) if (busy(at++)) total++;
  };
  return waitUntilStill({ sample, pause, still: 60, max: 600, ...options });
};

test("a still Mac waits one minute, a busy one until it has been still for a whole minute", async () => {
  assert.deepEqual(await watch(() => false), { still: true, waited: 60, last: { 7: 100 } });
  const busy = await watch((at) => at < 200);
  assert.equal(busy.still, true);
  assert.equal(busy.waited, 260);
  const interrupted = await watch((at) => at === 40);
  assert.equal(interrupted.waited, 105);
});

test("a Mac that never calms down is waited for ten minutes, measured anyway and named", async () => {
  const result = await watch(() => true);
  assert.equal(result.still, false);
  assert.equal(result.waited, 600);
  assert.match(waitText(result, 600), /still busy after 600 s, so this round may be disturbed/);
});

test("no daemon needs no wait, and an unreadable one or a skipped wait is said", async () => {
  const none = await waitUntilStill({ sample: () => ({}), pause: () => assert.fail("waited"), still: 60, max: 600 });
  assert.deepEqual([none.still, none.waited], [true, 0]);
  const unread = await waitUntilStill({ sample: () => null, pause: async () => {}, still: 60, max: 600 });
  assert.match(waitText(unread, 600), /couldn't read/);
  const skipped = await waitUntilStill({ sample: () => ({ 7: 1 }), pause: () => assert.fail("waited"), still: 0, max: 600 });
  assert.match(waitText(skipped, 600), /wasn't waited for/);
});

test("a round is disturbed when the daemon worked during it, also one that started meanwhile", () => {
  assert.equal(roundText({ 7: 100 }, { 7: 101 }), null);
  assert.match(roundText({ 7: 100 }, { 7: 142 }), /DISTURBED: fileproviderd used 42 s/);
  assert.match(roundText({ 7: 100 }, { 9: 30 }), /DISTURBED: fileproviderd used 30 s/);
  assert.match(roundText({ 7: 100 }, null), /can't say/);
});

test("ps rows are read by the program's own name, in every time format", () => {
  assert.deepEqual(readings(" 12 196:05.45 /System/Library/PrivateFrameworks/FileProvider.framework/Support/fileproviderd\n 13 0:01.00 /bin/zsh\n 14 1:00.00 /x/fileproviderd-helper\n"), { 12: 11765.45 });
  assert.equal(cpuSeconds("1:02:03.5"), 3723.5);
  assert.equal(cpuSeconds("2-01:00:00"), 176400);
});

test("both gates wait before each round and print and save what they saw", () => {
  for (const name of ["quick-gate", "stable-gate"]) {
    const gate = readFileSync(new URL(`./${name}.sh`, import.meta.url), "utf8");
    const loop = gate.slice(gate.indexOf("for r in "), gate.indexOf("\ndone\nverdict="));
    assert.match(loop, /quiet-mac\.mjs" wait [\s\S]*native-bench|quiet-mac\.mjs" wait [\s\S]*"\$\{bench\[@\]\}"/);
    assert.match(loop, /quiet-mac\.mjs" round /);
    assert.match(gate, /printf '%s\\n' "\$verdict" \$\{notes\[@\]\+"\$\{notes\[@\]\}"\} > "\$out\/verdict\.md"/);
  }
});
