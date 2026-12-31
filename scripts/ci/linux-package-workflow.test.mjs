import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { STUCK } from "../lib/stuck.mjs";
import { workflows } from "./workflows.mjs";

const { package: packaging, sign } = workflows["_os-linux"].jobs;
const bash = { skip: process.platform === "win32" && "drives bash scripts" };
const release = readFileSync(new URL("../build/linux/release.sh", import.meta.url), "utf8");

test("unsigned Linux packaging uses 8 vCPUs for x64 and 16 for arm64 on Blacksmith and signing stays on GitHub", () => {
  assert.equal(packaging["runs-on"], "${{ matrix.cpu == 'arm64' && 'blacksmith-16vcpu-ubuntu-2404-arm' || 'blacksmith-8vcpu-ubuntu-2404' }}");
  assert.doesNotMatch(JSON.stringify(packaging), /secrets\./);
  assert.equal(sign["runs-on"], "ubuntu-24.04");
  assert.match(JSON.stringify(sign), /secrets\.LINUX_UPDATE_ED_PRIVATE_KEY/);
  assert.equal(sign.needs, "package");
});

test("the release Flatpak is bundled with parallel XZ and the tools that encoder needs", () => {
  const step = packaging.steps.find(({ run }) => run?.includes("scripts/build/linux/release.sh"));
  assert.equal(step.env.ARDIA_FLATPAK_PARALLEL_XZ, "1");
  const [install] = step.run.split("scripts/build/linux/release.sh")[0].match(/apt-install\.sh .*/);
  for (const name of ["flatpak", "ostree", "gcc", "liblzma-dev"]) assert.ok(install.split(/\s+/).includes(name), name);
});

test("a uBlock Origin cache miss installs the engine's libraries before seeding", () => {
  const seed = packaging.steps.findIndex(({ uses }) => uses === "./.github/actions/ubo-seed");
  const install = packaging.steps[seed - 1];
  assert.equal(install.if, "steps.ubo.outputs.cache_hit != 'true'");
  for (const name of ["libnss3", "libgbm1", "libgtk-3-0t64"]) assert.ok(install.run.split(/\s+/).includes(name), name);
});

function pack(t, failing = "") {
  const dir = mkdtempSync(join(tmpdir(), "linux-package-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const script = (path, body) => {
    mkdirSync(dirname(join(dir, path)), { recursive: true });
    writeFileSync(join(dir, path), `#!/bin/bash\n${body}\n`, { mode: 0o755 });
  };
  for (const tool of ["flatpak", "flatpak-builder", "rpmbuild", "rpm", "rpm2cpio", "cpio", "tar", "gzip", "packaging/linux/arch/update-pkgbuild.sh"]) script(tool.includes("/") ? tool : `bin/${tool}`, "exit 0");
  script("bin/timeout", 'shift 3\nexec "$@"');
  symlinkSync(spawnSync("python3", ["-c", "import sys; print(sys.executable)"], { encoding: "utf8" }).stdout.trim(), join(dir, "real-python3"));
  script("bin/python3", `if [ "$2" = -c ]; then exec "$TEST_DIR/real-python3" "$@"; fi
case "$*" in
  *app_symbols.py*) name=symbols ;;
  *linux_formats.py*) name=flatpak ;;
  *--rpm*) name=rpm ;;
  *) name=formats ;;
esac
[ "$name" != "$FAILING" ] || { echo "$name broke"; exit 4; }`);
  for (const path of ["app.so.debug", "out/", "stage/"]) path.endsWith("/") ? mkdirSync(join(dir, path)) : writeFileSync(join(dir, path), "");
  const helpers = release.slice(release.indexOf("die() {"), release.indexOf("\ncpu=x64\n"));
  const formats = release.slice(release.indexOf("builds_lane() {"), release.indexOf('for built in "${built_names[@]}"; do\n  (cd "$out"'));
  const names = ["package", "deb", "rpm", "flatpak", "appimage", "cli", "symbols", "srcpkg"].map((name) => `${name}_name=${name}`).join(" ");
  const run = spawnSync("bash", ["-c", `set -euo pipefail
${helpers}
wait() {
  [ -e "$TEST_DIR/launched" ] || echo "\${#bg_pids[@]}" >"$TEST_DIR/launched"
  builtin wait "$@"
}
lane=all version=1.0.0 cpu=x64 arch_flag=--package flatpak_mode=all defer_flatpak_repo= cli_args=() SOURCE_DATE_EPOCH=1
out=$TEST_DIR/out stage_dir=$TEST_DIR/stage stage_root=$TEST_DIR/stage/ardia app_lib=$TEST_DIR/app.so pack=(python3 package.py) ${names}
${formats}
echo "built \${built_names[*]}"`], { cwd: dir, encoding: "utf8", env: { ...process.env, TEST_DIR: dir, FAILING: failing, PATH: `${join(dir, "bin")}:${process.env.PATH}` }, timeout: STUCK });
  return { ...run, launched: readFileSync(join(dir, "launched"), "utf8").trim() };
}

test("the package formats and the symbols archive all start before the release waits for any of them", bash, (t) => {
  const run = pack(t);
  assert.equal(run.status, 0, run.stderr);
  assert.equal(run.launched, "4");
  assert.equal(run.stdout.trim(), "built package deb appimage srcpkg symbols rpm flatpak");
  assert.equal(run.stderr, "");
});

for (const [name, message] of [["symbols", /symbols broke[\s\S]*packing the app library's symbols into symbols failed/], ["formats", /formats broke[\s\S]*packaging package deb appimage failed/]])
  test(`a failed ${name} build fails the release`, bash, (t) => {
    const run = pack(t, name);
    assert.equal(run.status, 1, run.stderr);
    assert.match(run.stderr, message);
    assert.doesNotMatch(run.stdout, /^built/m);
  });
