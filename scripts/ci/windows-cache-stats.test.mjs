import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, rmSync, truncateSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const ACTION = fileURLToPath(new URL("../../.github/actions/rust-env/", import.meta.url));
const MB = 2 ** 20;
const LIVE = "00000000000000aa";
const OLD = "00000000000000bb";
const GONE = "00000000000000cc";

function fixture(t, files) {
  const dir = mkdtempSync(join(tmpdir(), "windows-cache-stats-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  for (const [file, megabytes] of Object.entries(files)) {
    const path = join(dir, file);
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, "");
    truncateSync(path, megabytes * MB);
  }
  return dir;
}

function stats(dir, seconds = "60") {
  const run = spawnSync("python3", ["-I", join(ACTION, "windows-cache-stats.py"), dir, join(dir, "packed.tar.zst"), seconds], { encoding: "utf8" });
  assert.equal(run.status, 0, run.stderr);
  assert.match(run.stdout, /^Cargo cache pack stats: [^\n]+\n$/);
  return run.stdout.trim().replace(/ \(measured in \d+\.\d\ds\)$/, "");
}

test("the stats line sizes each kind of file in deps and finds orphaned and duplicate hashes", (t) => {
  const release = "target/x86_64-pc-windows-msvc/release";
  const dir = fixture(t, {
    "packed.tar.zst": 1.5,
    ".cargo/registry/cache/index/serde.crate": 2,
    ".cargo/git/db/repo/pack": 1,
    [`target/debug/.fingerprint/my-core-${LIVE}/lib-core`]: 0.5,
    [`target/debug/.fingerprint/my-core-${OLD}/lib-core`]: 0.5,
    [`target/debug/deps/libmy_core-${LIVE}.rlib`]: 4,
    [`target/debug/deps/libmy_core-${OLD}.rlib`]: 3,
    [`target/debug/deps/libmy_core-${GONE}.rlib`]: 2,
    [`target/debug/deps/libmy_core-${LIVE}.rmeta`]: 1,
    [`target/debug/deps/tests-${GONE}.exe`]: 5,
    [`target/debug/deps/tests-${LIVE}.pdb`]: 1,
    "target/debug/deps/plugin.dll": 2,
    "target/debug/deps/plugin.dll.lib": 1,
    [`target/debug/deps/my_core-${LIVE}.d`]: 1,
    [`target/debug/build/native-${GONE}/out/deps/generated-${GONE}.lib`]: 3,
    "target/debug/app.exe": 6,
    [`${release}/.fingerprint/my-core-${GONE}/lib-core`]: 1,
    [`${release}/deps/libmy_core-${GONE}.rlib`]: 7,
    [`${release}/deps/libmy_core-${LIVE}.rmeta`]: 1,
  });
  assert.equal(stats(dir), "Cargo cache pack stats: archive=1.5MB, target=39.0MB, .cargo=3.0MB, " +
    "deps/*.exe=5.0MB, deps/*.rlib=16.0MB, deps/*.rmeta=2.0MB, deps/*.lib=1.0MB, deps/*.dll=2.0MB, deps/*.pdb=1.0MB, " +
    "build/=3.0MB, .fingerprint/=2.0MB, incremental=0.0MB(0s), other=7.0MB, orphaned=3 files/8.0MB, duplicate=2 files/5.0MB");
});

test("the stats line counts compiler outputs that Cargo keeps in build/<crate>/<hash>/out", (t) => {
  const unit = (crate, hash, file) => `target/debug/build/${crate}/${hash}/${file}`;
  const dir = fixture(t, {
    "packed.tar.zst": 1,
    [unit("my-core", LIVE, "fingerprint/lib-core.json")]: 1,
    [unit("my-core", LIVE, `out/libmy_core-${LIVE}.rlib`)]: 4,
    [unit("my-core", OLD, "fingerprint/lib-core.json")]: 1,
    [unit("my-core", OLD, `out/libmy_core-${OLD}.rlib`)]: 6,
    [unit("my-core", GONE, `out/my_core-${GONE}.exe`)]: 5,
    [unit("first", LIVE, "fingerprint/build-script-build-script-build.json")]: 0,
    [unit("first", LIVE, `out/build_script_build-${LIVE}.exe`)]: 1,
    [unit("second", OLD, "fingerprint/build-script-build-script-build.json")]: 0,
    [unit("second", OLD, `out/build_script_build-${OLD}.exe`)]: 1,
    [unit("second", "00000000000000dd", "fingerprint/run-build-script-build-script-build.json")]: 0,
    [unit("second", "00000000000000dd", "out/native.lib")]: 2,
    [unit("second", "00000000000000dd", "stdout")]: 1,
  });
  assert.equal(stats(dir), "Cargo cache pack stats: archive=1.0MB, target=22.0MB, .cargo=0.0MB, " +
    "deps/*.exe=7.0MB, deps/*.rlib=10.0MB, deps/*.rmeta=0.0MB, deps/*.lib=0.0MB, deps/*.dll=0.0MB, deps/*.pdb=0.0MB, " +
    "build/=3.0MB, .fingerprint/=2.0MB, incremental=0.0MB(0s), other=0.0MB, orphaned=1 files/5.0MB, duplicate=1 files/4.0MB");
});

test("the stats line splits the staged incremental state by crate and leaves it out of other", (t) => {
  const staged = "target/windows-incremental";
  const dir = fixture(t, {
    "packed.tar.zst": 1,
    [`${staged}/ardia_ui-1a/s-h0-aa-svh0/query-cache.bin`]: 20,
    [`${staged}/ardia_ui-2b/s-h1-bb-svh1/query-cache.bin`]: 10,
    [`${staged}/ardia_ui-2b/s-h1-bb.lock`]: 0,
    [`${staged}/ardia_app-1a/s-h2-cc-svh2/deps/one.o`]: 25,
    [`${staged}/ardia_app-1a/s-h3-dd-working/one.o`]: 15,
    [`${staged}/ardia_state-1a/s-h4-ee-svh4/one.o`]: 4,
    [`${staged}/integration-1a/s-h5-ff-svh5/one.o`]: 3,
    [`${staged}/gpui-1a/s-h6-gg-svh6/one.o`]: 2,
    "target/debug/app.exe": 1,
  });
  const line = stats(dir);
  assert.match(line, /, target=80\.0MB, /);
  assert.ok(line.includes(", incremental=79.0MB(7s: ardia_app=40MB, ardia_ui=30MB, ardia_state=4MB, integration=3MB), other=1.0MB, orphaned="), line);
});

test("the stats line names the three largest parts of other once it passes 50 MB", (t) => {
  const release = "target/x86_64-pc-windows-msvc/ci-package";
  const files = {
    "packed.tar.zst": 1,
    [`target/debug/deps/my_core-${LIVE}.d`]: 4,
    [`target/debug/build/my-core/${LIVE}/out/my_core-${LIVE}.d`]: 5,
    [`target/debug/deps/my_core-${LIVE}.long-type.txt`]: 1,
    "target/debug/deps/nested/file.bin": 2,
    "target/debug/examples/one/demo.exe": 8,
    "target/debug/examples/two.exe": 7,
    [`${release}/ardia.pdb`]: 23,
  };
  assert.ok(stats(fixture(t, files)).includes(", other=50.0MB, orphaned="));
  const line = stats(fixture(t, { ...files, "target/gpui-lock-hash": 1 }));
  assert.ok(line.includes(", other=51.0MB, other_top=[x86_64-pc-windows-msvc/ci-package/ardia.pdb=23MB, debug/examples=15MB, deps/*.d=9MB], orphaned="), line);
});

test("measuring stops at its time limit", (t) => {
  const dir = fixture(t, { "packed.tar.zst": 1, "target/debug/app.exe": 1 });
  assert.equal(stats(dir, "0"), "Cargo cache pack stats: skipped, because measuring took over 0s");
});

test("the time limit also stops the listing of one large folder", (t) => {
  const dir = fixture(t, { "deps/a.dll": 0, "deps/b.dll": 0, "deps/c.dll": 0 });
  const script = `
import itertools, runpy, sys, time
stats = runpy.run_path(sys.argv[1])
ticks = itertools.count()
time.monotonic = lambda: next(ticks)
try:
    print(len(stats["Stats"](2).entries(sys.argv[2])))
except stats["OutOfTime"]:
    print("stopped")
`;
  const run = spawnSync("python3", ["-I", "-c", script, join(ACTION, "windows-cache-stats.py"), join(dir, "deps")], { encoding: "utf8" });
  assert.equal(run.status, 0, run.stderr);
  assert.equal(run.stdout, "stopped\n");
});

for (const [name, python, line] of [
  ["logs one stats line for the archive it made", null, /^Cargo cache pack stats: archive=\d+\.\dMB, target=1\.0MB, \.cargo=2\.0MB, [^\n]+\n$/],
  ["still packs when Python fails", "exit 1", /^$/],
]) test(`windows-cache.sh pack ${name}`, (t) => {
  const dir = fixture(t, { "ws/target/debug/app.exe": 1, "home/.cargo/registry/cache/index/serde.crate": 2 });
  const bin = join(dir, "bin");
  mkdirSync(bin);
  const stub = (command, body) => writeFileSync(join(bin, command), `#!/bin/bash\n${body}\n`, { mode: 0o755 });
  stub("cygpath", 'echo "$2"');
  stub("zstd.exe", "exec cat");
  if (python) for (const command of ["python", "python3"]) stub(command, python);
  const run = spawnSync("bash", [join(ACTION, "windows-cache.sh"), "pack"], {
    cwd: join(dir, "ws"), encoding: "utf8",
    env: { ...process.env, PATH: `${bin}:${process.env.PATH}`, SYSTEMROOT: dir, RUNNER_TEMP: dir, HOME: join(dir, "home"), CACHE_PATHS: "~/.cargo/registry/cache\ntarget\n" },
  });
  assert.equal(run.status, 0, run.stderr);
  assert.match(run.stdout, line);
  assert.ok(existsSync(join(dir, "ws/target/cargo-cache.tar.zst")));
});
