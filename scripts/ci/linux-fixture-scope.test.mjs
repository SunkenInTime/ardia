import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { closeSync, copyFileSync, mkdirSync, mkdtempSync, openSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import "../lib/scratch-git.mjs";
import { changedPaths, editsEngine, REPO, scope, suiteFiles, triggered } from "./linux-fixture-scope.mjs";

const fake = new Map([
  ["engine/linux/tests/test_keys.py", "(REPO / 'crates/ui/src/keybindings.rs').read_text()"],
  ["engine/linux/tests/test_live.py", "state_live = REPO / 'crates/state/src/live'"],
  ["engine/linux/tests/test_blocker.py", "run(['node', '--test', TESTS / 'blocker_bridge.test.mjs'])"],
  ["engine/linux/tests/blocker_bridge.test.mjs", 'readFileSync(new URL("../../../crates/app/src/content_blocker/scripts.rs", import.meta.url))'],
  ["engine/linux/tests/orphan.mjs", 'readFileSync("crates/app/src/orphan.rs")'],
  ["engine/patches/build/tests/test_docs.py", "(REPO / 'spec/engine/build.md').read_text()"],
  ["engine/patches/build/tests/test_imported.py", "VALUE = 1"],
  ["engine/patches/build/tests/test_importer.py", "from test_imported import VALUE"],
  ["engine/patches/build/tests/test_orphan_imported.py", "VALUE = 2"],
  ["engine/patches/build/tests/orphan_helper.py", "import test_orphan_imported"],
  ["engine/chromium/src/chrome/browser/ardia/tests/test_chromium_unit.py", "pass"],
  ["engine/desktop/tests/test_desktop_unit.py", "pass"],
]);

const fakeGlobs = [
  "crates/ui/src/keybindings.rs",
  "crates/state/src/live/**",
  "crates/app/src/content_blocker/scripts.rs",
  "crates/app/src/orphan.rs",
  "engine/patches/**",
  "engine/chromium/**",
  "engine/desktop/**",
  "packages/*/package.json",
  "spec/engine/build.md",
  "infra/site/nginx.conf",
];

test("a change whose only fixture inputs are crate sources, suite test entries, or allowlisted text-read files runs just those fixture modules", () => {
  assert.deepEqual(scope(["crates/ui/src/keybindings.rs", "crates/ui/src/unread.rs", "spec/notes.md", "third_party/gpui/gpui/src/app.rs"], fake, fakeGlobs), ["engine/linux/tests/test_keys.py"], "paths that don't start the workflow can't change a fixture");
  assert.deepEqual(scope(["crates/state/src/live/new_file.rs"], fake, fakeGlobs), ["engine/linux/tests/test_live.py"]);
  assert.deepEqual(scope(["crates/app/src/content_blocker/scripts.rs"], fake, fakeGlobs), ["engine/linux/tests/test_blocker.py"], "a helper's reader is the module that runs it");
  const fakeWithTests = [...fakeGlobs, "engine/linux/**"];
  assert.deepEqual(scope(["engine/linux/tests/test_keys.py"], fake, fakeWithTests), ["engine/linux/tests/test_keys.py"]);
  assert.deepEqual(scope(["engine/patches/build/tests/test_docs.py"], fake, fakeWithTests), ["engine/patches/build/tests/test_docs.py"]);
  assert.deepEqual(scope(["engine/chromium/src/chrome/browser/ardia/tests/test_chromium_unit.py"], fake, fakeWithTests), ["engine/chromium/src/chrome/browser/ardia/tests/test_chromium_unit.py"]);
  assert.deepEqual(scope(["engine/desktop/tests/test_desktop_unit.py"], fake, fakeWithTests), ["engine/desktop/tests/test_desktop_unit.py"]);
  assert.deepEqual(
    scope(["engine/patches/build/tests/test_imported.py"], fake, fakeWithTests),
    ["engine/patches/build/tests/test_imported.py", "engine/patches/build/tests/test_importer.py"],
    "sibling suite entries that import a test entry run alongside it",
  );
  assert.equal(scope(["engine/patches/build/tests/test_orphan_imported.py"], fake, fakeWithTests), null, "an orphan helper importing a test entry runs every fixture");
  assert.deepEqual(scope(["spec/engine/build.md"], fake, fakeWithTests), ["engine/patches/build/tests/test_docs.py"]);
  assert.equal(scope(["infra/site/nginx.conf"], fake, fakeWithTests), null, "an allowlisted text-read file with no reader runs every fixture");
  assert.equal(scope(["crates/ui/src/keybindings.rs", "infra/site/nginx.conf"], fake, fakeWithTests), null, "an unreadable allowlisted file fails closed even alongside a scoped crate");
  assert.deepEqual(
    scope(["crates/state/src/live/new_file.rs", "engine/linux/tests/test_keys.py", "spec/engine/build.md"], fake, fakeWithTests),
    ["engine/linux/tests/test_keys.py", "engine/linux/tests/test_live.py", "engine/patches/build/tests/test_docs.py"],
  );
  assert.equal(scope(["engine/linux/tests/orphan.mjs"], fake, fakeWithTests), null, "a non-entry helper file runs every fixture");
  assert.equal(scope(["engine/linux/tests/test_deleted.py"], fake, fakeWithTests), null, "a deleted test file runs every fixture");
  assert.equal(scope(["engine/patches/build/tests/test_deleted.py"], fake, fakeWithTests), null, "a deleted test file in any suite runs every fixture");
});

test("a path the workflow leaves out can't widen a scoped change", () => {
  const globs = ["scripts/build/linux/**", "!scripts/build/linux/**/*.test.mjs", "crates/ui/src/keybindings.rs"];
  assert.deepEqual(["scripts/build/linux/a.sh", "scripts/build/linux/a.test.mjs", "scripts/build/linux/lib/b.test.mjs", "spec/a.md"].map((path) => triggered(globs, path)), [true, false, false, false]);
  assert.deepEqual(scope(["crates/ui/src/keybindings.rs", "scripts/build/linux/a.test.mjs"], fake, globs), ["engine/linux/tests/test_keys.py"]);
  assert.equal(scope(["crates/ui/src/keybindings.rs", "scripts/build/linux/a.sh"], fake, globs), null);
});

test("any other fixture input runs every Linux engine fixture", () => {
  assert.equal(scope([], fake, fakeGlobs), null, "an unknown diff runs everything");
  assert.equal(scope(["crates/ui/src/keybindings.rs", "engine/patches/series"], fake, fakeGlobs), null);
  assert.equal(scope(["crates/ui/src/keybindings.rs", "packages/sync/package.json"], fake, fakeGlobs), null);
  assert.equal(scope(["crates/app/src/orphan.rs"], fake, fakeGlobs), null, "a helper no module runs can't be scoped");
  assert.equal(scope(["spec/notes.md"], fake, fakeGlobs), null, "nothing to pick falls back to everything");
});

function probe(name) {
  return `import os, pathlib, time, unittest

class T(unittest.TestCase):
    def test_probe(self):
        events = pathlib.Path(os.environ["FIXTURE_PROBE"])
        with events.open("a") as log:
            print("start ${name}", file=log)
        expected = int(os.environ["FIXTURE_MEET"])
        deadline = time.monotonic() + 60
        while events.read_text().count("start ") < expected:
            if time.monotonic() >= deadline:
                self.fail(f"waiting for {expected} probes: {events.read_text()}")
            time.sleep(0.02)
        with events.open("a") as log:
            print("end ${name}", file=log)
`;
}

function assertOverlap(events, names) {
  assert.deepEqual(events.slice(0, names.length).sort(), names.map((name) => `start ${name}`));
  assert.deepEqual(events.slice(names.length).sort(), names.map((name) => `end ${name}`));
}

function runner(t) {
  const root = mkdtempSync(join(tmpdir(), "linux-fixtures-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  mkdirSync(join(root, "engine/scripts"), { recursive: true });
  copyFileSync(join(REPO, "engine/scripts/linux-fixtures.sh"), join(root, "engine/scripts/linux-fixtures.sh"));
  const put = (path, text) => {
    mkdirSync(dirname(join(root, path)), { recursive: true });
    writeFileSync(join(root, path), text);
  };
  put("engine/linux/tests/helper.py", "VALUE = 1\n");
  put("engine/linux/tests/test_ok.py", "import unittest\nimport helper\nclass T(unittest.TestCase):\n    def test_it(self):\n        self.assertEqual(helper.VALUE, 1)\n");
  put("engine/desktop/tests/desktop_helper.py", "VALUE = 2\n");
  put("engine/desktop/tests/test_desktop_ok.py", "import pathlib, unittest\nimport desktop_helper\nclass T(unittest.TestCase):\n    def test_it(self):\n        self.assertEqual(desktop_helper.VALUE, 2)\n        self.assertEqual(pathlib.Path.cwd().name, 'tests')\n");
  put("engine/patches/build/tests/test_fails.py", "import unittest\nclass T(unittest.TestCase):\n    def test_it(self):\n        self.fail('boom')\n");
  put("engine/linux/tests/ok.test.mjs", "import test from 'node:test';\ntest('ok', () => {});\n");
  for (const name of ["a", "b", "c"]) {
    put(`engine/linux/tests/test_alone_${name}.py`, probe(name));
  }
  let runs = 0;
  return (jobs, only) => {
    const events = join(root, `events-${++runs}`);
    const fd = openSync(events, "a");
    try {
      const run = spawnSync("bash", [join(root, "engine/scripts/linux-fixtures.sh"), "--jobs", String(jobs), "--logs", join(root, `logs-${runs}`), "--only", only], {
        encoding: "utf8",
        env: { ...process.env, FIXTURE_PROBE: events, FIXTURE_MEET: String(jobs) },
        stdio: ["ignore", fd, "pipe"],
      });
      return { ...run, stdout: readFileSync(events, "utf8") };
    } finally {
      closeSync(fd);
    }
  };
}

test("linux-fixtures.sh --only runs just the listed modules, from the directory each suite runs in, and fails on any failure", (t) => {
  const run = runner(t);
  const ok = run(2, "engine/linux/tests/test_ok.py,engine/desktop/tests/test_desktop_ok.py,engine/linux/tests/ok.test.mjs");
  assert.equal(ok.status, 0, ok.stdout + ok.stderr);
  assert.match(ok.stdout, /the 3 Linux engine fixture modules this change reaches passed/);
  const failed = run(2, "engine/linux/tests/test_ok.py,engine/patches/build/tests/test_fails.py");
  assert.equal(failed.status, 1, failed.stdout + failed.stderr);
  assert.match(failed.stdout, /^failed: engine-patches-build-tests-test_fails\.py$/m);
  assert.equal(run(2, "engine/linux/tests/missing.py").status, 64);
});

test("linux-fixtures.sh --only never runs more modules at once than --jobs allows", (t) => {
  const run = runner(t);
  const names = ["a", "b", "c"];
  const alone = names.map((name) => `engine/linux/tests/test_alone_${name}.py`).join(",");
  const serial = run(1, alone);
  assert.equal(serial.status, 0, serial.stdout + serial.stderr);
  assert.deepEqual(
    serial.stdout.match(/^(?:start \w+|end \w+|ok)\b/gm),
    names.flatMap((name) => [`start ${name}`, `end ${name}`, "ok"]),
    "each module must report success before the next starts",
  );
  assert.match(serial.stdout, /the 3 Linux engine fixture modules this change reaches passed/);
  const together = run(3, alone);
  assert.equal(together.status, 0, together.stdout + together.stderr);
  assertOverlap(together.stdout.match(/^(?:start|end) \w+$/gm), names);
});

function fullRunner(t) {
  const root = mkdtempSync(join(tmpdir(), "linux-fixtures-full-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  mkdirSync(join(root, "engine/scripts"), { recursive: true });
  copyFileSync(join(REPO, "engine/scripts/linux-fixtures.sh"), join(root, "engine/scripts/linux-fixtures.sh"));
  const put = (path, text) => {
    mkdirSync(dirname(join(root, path)), { recursive: true });
    writeFileSync(join(root, path), text);
  };
  put("engine/chromium/src/chrome/browser/ardia/tests/test_chromium.py", probe("chromium"));
  put("engine/linux/tests/test_module.py", probe("module"));
  put("engine/linux/tests/test_broken.py", "import os, unittest\nclass T(unittest.TestCase):\n    def test_it(self):\n        self.assertNotEqual(os.environ.get('FIXTURE_BREAK'), '1')\n");
  put("engine/linux/tests/test_vanish.py", "import os, signal, subprocess, unittest\nclass T(unittest.TestCase):\n    def test_it(self):\n        if os.environ.get('FIXTURE_VANISH') == '1':\n            wrapper = int(subprocess.check_output(['ps', '-o', 'ppid=', '-p', str(os.getppid())]).strip())\n            os.kill(wrapper, signal.SIGKILL)\n");
  put("engine/patches/build/tests/test_ok.py", "import unittest\nclass T(unittest.TestCase):\n    def test_it(self):\n        pass\n");
  put("engine/desktop/tests/test_ok.py", "import unittest\nclass T(unittest.TestCase):\n    def test_it(self):\n        pass\n");
  put("engine/linux/tests/bootstrap.test.mjs", "import test from 'node:test';\ntest('ok', () => {});\n");
  writeFileSync(join(root, "xargs"), `#!/bin/sh
echo "xargs $1 $2" >&2
PATH="$ORIGINAL_PATH" exec xargs "$@"
`, { mode: 0o755 });
  let runs = 0;
  return (jobs, env = {}) => {
    const log = join(root, `probe-${++runs}.log`);
    const run = spawnSync("bash", [join(root, "engine/scripts/linux-fixtures.sh"), "--jobs", String(jobs), "--logs", join(root, `logs-${runs}`)], {
      encoding: "utf8",
      env: {
        ...process.env,
        ORIGINAL_PATH: process.env.PATH,
        PATH: `${root}:${process.env.PATH}`,
        FIXTURE_PROBE: log,
        FIXTURE_MEET: String(jobs),
        ...env,
      },
    });
    const events = run.status === 0 ? readFileSync(log, "utf8").trim().split("\n") : [];
    return { ...run, events };
  };
}

test("linux-fixtures.sh runs the Chromium suite and the ardiacore-linux modules in one --jobs pool: serial at 1, overlapping at 2", (t) => {
  const run = fullRunner(t);
  const serial = run(1);
  assert.equal(serial.status, 0, serial.stdout + serial.stderr);
  assert.match(serial.stderr, /^xargs -P 1$/m, "the full pool must allow only one worker even when probes start far apart");
  assert.deepEqual(serial.events, ["start chromium", "end chromium", "start module", "end module"]);
  const together = run(2);
  assert.equal(together.status, 0, together.stdout + together.stderr);
  assertOverlap(together.events, ["chromium", "module"]);
  for (const name of ["chromium-ardia-tests", "patches-build-tests", "ardiacore-desktop-tests", "ardiacore-linux-bootstrap"]) {
    assert.match(together.stdout, new RegExp(`^ok    \\d+s  ${name}$`, "m"));
  }
  assert.match(together.stdout, /^ok    \d+s  ardiacore-linux-tests \(3 modules, shard 1 of 1\)$/m);
  assert.match(together.stdout, /^ {8}\d+s  test_module$/m);
  assert.match(together.stdout, /^all Linux engine fixtures passed \(shard 1 of 1\)$/m);
});

test("linux-fixtures.sh runs chromium-ardia-tests modules in parallel across the unified pool", (t) => {
  const root = mkdtempSync(join(tmpdir(), "linux-fixtures-chromium-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  mkdirSync(join(root, "engine/scripts"), { recursive: true });
  copyFileSync(join(REPO, "engine/scripts/linux-fixtures.sh"), join(root, "engine/scripts/linux-fixtures.sh"));
  const put = (path, text) => {
    mkdirSync(dirname(join(root, path)), { recursive: true });
    writeFileSync(join(root, path), text);
  };
  for (const name of ["a", "b"]) {
    put(`engine/chromium/src/chrome/browser/ardia/tests/test_${name}.py`, probe(name));
  }
  const result = spawnSync("bash", [join(root, "engine/scripts/linux-fixtures.sh"), "--jobs", "2", "--logs", join(root, "logs")], {
    encoding: "utf8",
    env: { ...process.env, FIXTURE_PROBE: join(root, "events"), FIXTURE_MEET: "2" },
  });
  assert.equal(result.status, 0, result.stdout + result.stderr);
  assertOverlap(readFileSync(join(root, "events"), "utf8").trim().split("\n"), ["a", "b"]);
  assert.match(result.stdout, /^ok    \d+s  chromium-ardia-tests$/m);
  assert.match(result.stdout, /all Linux engine fixtures passed \(shard 1 of 1\)/);
});

test("linux-fixtures.sh fails a full run on any failed module or suite and names it", (t) => {
  const run = fullRunner(t);
  const broken = run(2, { FIXTURE_BREAK: "1" });
  assert.equal(broken.status, 1, broken.stdout + broken.stderr);
  assert.match(broken.stdout, /^FAIL  ardiacore-linux-tests test_broken \(.*ardiacore-linux-test_broken\.log\)$/m);
  assert.match(broken.stdout, /^failed: ardiacore-linux-test_broken$/m);
  assert.doesNotMatch(broken.stdout, /all Linux engine fixtures passed/);
});

test("linux-fixtures.sh fails a full run when a task's runner dies before it reports, instead of passing what never ran", (t) => {
  const run = fullRunner(t);
  const vanished = run(1, { FIXTURE_VANISH: "1" });
  assert.equal(vanished.status, 1, vanished.stdout + vanished.stderr);
  assert.match(vanished.stdout, /^FAIL  ardiacore-linux-test_vanish reported no result, so it never ran or its runner died /m);
  assert.match(vanished.stdout, /^failed: .*ardiacore-linux-test_vanish/m);
  assert.doesNotMatch(vanished.stdout, /^ok    \d+s  ardiacore-linux-tests\b/m);
  assert.doesNotMatch(vanished.stdout, /all Linux engine fixtures passed/);
});

test("linux-fixtures.sh does not print ok for chromium-ardia-tests when a Chromium runner dies before reporting", (t) => {
  const root = mkdtempSync(join(tmpdir(), "linux-fixtures-chromium-vanish-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  mkdirSync(join(root, "engine/scripts"), { recursive: true });
  copyFileSync(join(REPO, "engine/scripts/linux-fixtures.sh"), join(root, "engine/scripts/linux-fixtures.sh"));
  const put = (path, text) => {
    mkdirSync(dirname(join(root, path)), { recursive: true });
    writeFileSync(join(root, path), text);
  };
  put(
    "engine/chromium/src/chrome/browser/ardia/tests/test_ok.py",
    "import unittest\nclass T(unittest.TestCase):\n    def test_ok(self): self.assertTrue(True)\n",
  );
  put(
    "engine/chromium/src/chrome/browser/ardia/tests/test_vanish.py",
    "import os, signal, subprocess, unittest\nclass T(unittest.TestCase):\n    def test_vanish(self):\n        wrapper = int(subprocess.check_output(['ps', '-o', 'ppid=', '-p', str(os.getppid())]).strip())\n        os.kill(wrapper, signal.SIGKILL)\n",
  );
  const result = spawnSync("bash", [join(root, "engine/scripts/linux-fixtures.sh"), "--jobs", "2", "--logs", join(root, "logs")], { encoding: "utf8" });
  assert.equal(result.status, 1, result.stdout + result.stderr);
  assert.match(result.stdout, /^FAIL  chromium-ardia-test_vanish reported no result, so it never ran or its runner died /m);
  assert.doesNotMatch(result.stdout, /^ok    \d+s  chromium-ardia-tests$/m);
  assert.doesNotMatch(result.stdout, /all Linux engine fixtures passed/);
});

test("linux-fixtures.sh splits patches-build-tests per file, ardiacore-desktop-tests per class, shards bootstrap.test.mjs to shard 1, and supports --list", (t) => {
  const root = mkdtempSync(join(tmpdir(), "linux-fixtures-split-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  mkdirSync(join(root, "engine/scripts"), { recursive: true });
  copyFileSync(join(REPO, "engine/scripts/linux-fixtures.sh"), join(root, "engine/scripts/linux-fixtures.sh"));
  const put = (path, text) => {
    mkdirSync(dirname(join(root, path)), { recursive: true });
    writeFileSync(join(root, path), text);
  };
  put("engine/patches/build/tests/test_a.py", "import unittest\nclass A(unittest.TestCase):\n    def test_a(self): pass\n");
  put("engine/patches/build/tests/test_b.py", "import unittest\nclass B(unittest.TestCase):\n    def test_b(self): pass\n");
  put(
    "engine/desktop/tests/test_desktop_layer.py",
    "import unittest\nclass AlphaTests(unittest.TestCase):\n    def test_a(self): pass\nclass BetaTests(unittest.TestCase):\n    def test_b(self): pass\n",
  );
  put("engine/linux/tests/bootstrap.test.mjs", "import test from 'node:test';\ntest('ok', () => {});\n");
  const list1 = spawnSync("bash", [join(root, "engine/scripts/linux-fixtures.sh"), "--list", "--shard", "1/2"], { encoding: "utf8" });
  const list2 = spawnSync("bash", [join(root, "engine/scripts/linux-fixtures.sh"), "--list", "--shard", "2/2"], { encoding: "utf8" });
  assert.equal(list1.status, 0, list1.stderr);
  assert.equal(list2.status, 0, list2.stderr);
  assert.match(list1.stdout, /^patches patches-build-test_a test_a\.py$/m);
  assert.match(list2.stdout, /^patches patches-build-test_b test_b\.py$/m);
  assert.match(list1.stdout, /^desktop ardiacore-desktop-test_desktop_layer-AlphaTests test_desktop_layer\.AlphaTests$/m);
  assert.match(list2.stdout, /^desktop ardiacore-desktop-test_desktop_layer-BetaTests test_desktop_layer\.BetaTests$/m);
  assert.match(list1.stdout, /^node ardiacore-linux-bootstrap /m);
  assert.doesNotMatch(list2.stdout, /^node ardiacore-linux-bootstrap /m);
  const run2 = spawnSync("bash", [join(root, "engine/scripts/linux-fixtures.sh"), "--jobs", "2", "--shard", "2/2", "--logs", join(root, "logs2")], { encoding: "utf8" });
  assert.equal(run2.status, 0, run2.stdout + run2.stderr);
  assert.match(run2.stdout, /^ok    \d+s  patches-build-tests$/m);
  assert.match(run2.stdout, /^ok    \d+s  ardiacore-desktop-tests$/m);
  assert.doesNotMatch(run2.stdout, /ardiacore-linux-bootstrap/);
});

test("batched Linux fixtures run every listed method once and reuse class setup", (t) => {
  const root = mkdtempSync(join(tmpdir(), "linux-fixture-methods-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const dir = join(root, "engine/linux/tests");
  mkdirSync(dir, { recursive: true });
  mkdirSync(join(root, "engine/scripts"), { recursive: true });
  const script = join(root, "engine/scripts/linux-fixtures.sh");
  copyFileSync(join(REPO, "engine/scripts/linux-fixtures.sh"), script);
  for (const name of ["test_import", "test_page_state"]) {
    writeFileSync(join(dir, `${name}.py`), `import unittest
class Cases(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        with open("calls", "a") as log:
            print(__name__, file=log)
    def setUp(self):
        with open("calls", "a") as log:
            print(self.id(), file=log)
    def test_a(self): pass
    def test_b(self): pass
    def test_c(self): pass
    def test_d(self): pass
`);
  }
  const run = spawnSync("bash", [script, "--jobs", "2", "--logs", join(root, "logs")], { encoding: "utf8" });
  assert.equal(run.status, 0, run.stdout + run.stderr);
  const calls = readFileSync(join(dir, "calls"), "utf8").trim().split("\n");
  const expected = ["test_import", "test_import", "test_page_state"];
  for (const name of ["test_import", "test_page_state"]) {
    for (const method of "abcd") expected.push(`${name}.Cases.test_${method}`);
  }
  assert.deepEqual(calls.sort(), expected.sort());
});

test("all five Linux fixture shards partition the full task list and preserve unittest discovery", () => {
  const list = (...args) => {
    const run = spawnSync("bash", ["engine/scripts/linux-fixtures.sh", "--list", ...args], { cwd: REPO, encoding: "utf8" });
    assert.equal(run.status, 0, run.stderr);
    return run.stdout.trim().split("\n").filter(Boolean);
  };
  const full = list();
  const shards = Array.from({ length: 5 }, (_, i) => list("--shard", `${i + 1}/5`));
  assert.deepEqual(shards.flat().sort(), [...full].sort());
  assert.equal(new Set(full.map((row) => row.split(" ")[1])).size, full.length);
  assert.ok(shards.every((rows) => rows.length));
  const imports = shards.filter((rows) => rows.some((row) => row.includes(" test_import.")));
  assert.equal(imports.length, 2);
  const heavyImport = shards.find((rows) => rows.some((row) => row.includes(" test_import.FormatTests.test_nested_bookmark_html")));
  assert.ok(heavyImport && !heavyImport.some((row) => / test_(document_close|hand_off|page_host_join)\./.test(row)));
  const shardOf = (marker) => {
    const idx = shards.findIndex((rows) => rows.some((row) => row.includes(marker)));
    assert.notEqual(idx, -1, `missing fixture marker: ${marker}`);
    return idx;
  };
  const heaviest = [
    "test_page_reads_hit_probes_clicks_and_settles_take_their_fast_paths",
    " test_hand_off.",
    " test_page_host_join.",
    " test_import.FormatTests.test_nested_bookmark_html",
  ];
  const heaviestShards = new Set(heaviest.map(shardOf));
  assert.equal(heaviestShards.size, heaviest.length, "top four heaviest fixtures stay on distinct shards");
  assert.notEqual(
    shardOf("test_screenshot_fast_paths_compile_and_pass_under_sanitizers"),
    shardOf("test_mojo_snapshot_and_hit_probe_parity_and_fallback"),
    "test_screenshot_fast_paths and test_mojo_snapshot stay on distinct shards",
  );
  assert.notEqual(
    shardOf("test_page_reads_hit_probes_clicks_and_settles_take_their_fast_paths"),
    shardOf("test_atomic_act_settle_observe_under_sanitizers"),
    "test_page_reads and test_atomic_act stay on distinct shards",
  );
  assert.ok(!shards.at(-1).some((row) => row.includes(" test_page_host_join.")), "toolchain shard does not also carry test_page_host_join");
  assert.ok(!shards.at(-1).some((row) => row.includes(" test_hand_off.")), "toolchain shard does not also carry test_hand_off");
  assert.ok(!shards.at(-1).some((row) => row.includes(" test_document_close.")), "toolchain shard does not also carry test_document_close");
  assert.ok(!shards.at(-1).some((row) => row.includes(" test_desktop_layer.RulesetHoldTests")), "toolchain shard does not also carry RulesetHoldTests");
  assert.ok(shards.at(-1).some((row) => row.includes(" test_sync.")));
  assert.ok(shards.at(-1).some((row) => row.endsWith(" test_live")));
  assert.ok(!shards.slice(0, -1).flat().some((row) => / test_(sync|live)(\.|$)/.test(row)));
  assert.ok(shards[0].some((row) => row.startsWith("node ardiacore-linux-bootstrap ")));
  for (const prefix of ["test_import.ReaderTests.", "test_utility_close.", "test_cli_track_c.", "test_documents."]) {
    assert.ok(shards.filter((rows) => rows.some((row) => row.includes(` ${prefix}`))).length > 1, prefix);
  }
  for (const [dir, modules, depth] of [
    ["engine/linux/tests", ["test_import", "test_import_followups", "test_import_zen", "test_documents", "test_utility_close", "test_sync", "test_page_state", "test_page_host_join", "test_document_close", "test_hand_off"], 3],
    ["engine/patches/build/tests", ["test_linux_engine"], 2],
    ["engine/desktop/tests", ["test_shared_ops"], 3],
    ["engine/chromium/src/chrome/browser/ardia/tests", ["test_cli_media_lean", "test_cli_fastpaths", "test_cli_agentic_track_b", "test_cli_track_c"], 3],
  ]) {
    const targets = full.map((row) => row.split(" ")[2]).filter((target) => modules.includes(target.split(".")[0]));
    assert.ok(targets.every((target) => target.split(".").length === depth && !target.endsWith(".py")));
    const check = spawnSync("python3", ["-B", "-c", `
import sys, unittest
def cases(suite):
    for item in suite:
        if isinstance(item, unittest.TestSuite):
            yield from cases(item)
        else:
            yield item.id()
loader = unittest.TestLoader()
expected = sorted(cases(loader.loadTestsFromNames(sys.argv[1].split())))
actual = sorted(cases(loader.loadTestsFromNames(sys.argv[2:])))
assert not loader.errors, loader.errors
assert expected and expected == actual, (expected, actual)
`, modules.join(" "), ...targets], { cwd: join(REPO, dir), encoding: "utf8" });
    assert.equal(check.status, 0, check.stderr);
  }
});

test("linux-fixtures.sh --pure-python passes only for AST-verified pure-Python text tests in the Linux test job", (t) => {
  const root = mkdtempSync(join(tmpdir(), "linux-fixtures-pure-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  mkdirSync(join(root, "engine/scripts"), { recursive: true });
  copyFileSync(join(REPO, "engine/scripts/linux-fixtures.sh"), join(root, "engine/scripts/linux-fixtures.sh"));
  const put = (path, text) => {
    mkdirSync(dirname(join(root, path)), { recursive: true });
    writeFileSync(join(root, path), text);
  };
  put("engine/linux/tests/test_text_a.py", "import pathlib, re, unittest\nfrom support import LINUX, between\nclass T(unittest.TestCase):\n    def test_a(self): pass\n");
  put("engine/linux/tests/test_text_b.py", "import json, unittest\nclass T(unittest.TestCase):\n    def test_b(self): pass\n");
  put("engine/linux/tests/test_subproc.py", "import subprocess, unittest\nclass T(unittest.TestCase):\n    def test_s(self): pass\n");
  put("engine/linux/tests/test_cpp.py", "import unittest\nfrom support import run_ok_program\nclass T(unittest.TestCase):\n    def test_c(self): pass\n");
  put("engine/linux/tests/test_sys.py", "import os, unittest\nclass T(unittest.TestCase):\n    def test_x(self): os.system('true')\n");
  put("engine/linux/tests/test_broken.py", "def broken(:\n");
  put("engine/linux/tests/ok.test.mjs", "import test from 'node:test';\n");
  const check = (only, cwd = root) =>
    spawnSync("bash", [join(cwd, "engine/scripts/linux-fixtures.sh"), "--pure-python", "--only", only], { cwd, encoding: "utf8" }).status;
  assert.equal(check("engine/linux/tests/test_text_a.py"), 0);
  assert.equal(check("engine/linux/tests/test_text_a.py,engine/linux/tests/test_text_b.py"), 0);
  for (const bad of [
    "engine/linux/tests/test_subproc.py",
    "engine/linux/tests/test_cpp.py",
    "engine/linux/tests/test_sys.py",
    "engine/linux/tests/test_broken.py",
    "engine/linux/tests/ok.test.mjs",
    "engine/linux/tests/missing.py",
    "engine/linux/tests/test_text_a.py,engine/linux/tests/test_cpp.py",
  ]) {
    assert.equal(check(bad), 1, bad);
  }
  assert.equal(check("engine/linux/tests/test_tab_wake.py,engine/linux/tests/test_shell_curtain.py", REPO), 0);
  for (const native of [
    "engine/linux/tests/test_cast.py",
    "engine/linux/tests/test_page_keys.py",
    "engine/linux/tests/test_app_host.py",
    "engine/linux/tests/test_import.py",
    "engine/linux/tests/test_sync.py",
    "engine/linux/tests/bootstrap.test.mjs",
  ]) {
    assert.equal(check(native, REPO), 1, native);
  }
});
