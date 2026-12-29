import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { chmodSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { testFolder } from "../lib/test-folder.mjs";

const root = fileURLToPath(new URL("../..", import.meta.url));
const script = join(root, "scripts/release/cli-sign-macos.sh");
const VERSION = "7.7.7";
const BUILD = `${VERSION}+0123456789ab`;
const TEAM = "U5L5T3NGVV";

function makeExec(file, content) {
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, content, { mode: 0o755 });
  chmodSync(file, 0o755);
}

function runCheck({ extraMachO = false, failFile = false, failFind = false } = {}) {
  const work = testFolder("cli-sign-macos-");
  const assets = join(work, "assets");
  const bin = join(work, "bin");
  mkdirSync(assets, { recursive: true });
  mkdirSync(bin, { recursive: true });

  for (const [archive, top] of [
    [`cli-plugin-${VERSION}-macos-arm64.tar.gz`, "cli"],
    [`ardia-cli-${VERSION}-macos-arm64.tar.gz`, `ardia-cli-${VERSION}`],
  ]) {
    const stage = join(work, `stage-${top}`);
    const dir = join(stage, top);
    makeExec(join(dir, "bin/ardia"), `#!/bin/sh\necho "ardia ${VERSION}"\n: ${BUILD}\n`);
    makeExec(join(dir, "bin/ardia-core"), `#!/bin/sh\necho "ardia ${VERSION}"\n: ${BUILD}\n`);
    makeExec(join(dir, "bin/ardia-libc.so"), "MACHO_ADDON\n");
    makeExec(join(dir, "libexec/esbuild"), "MACHO_ESBUILD\n");
    writeFileSync(join(dir, "plugin.json"), `{"version":"${VERSION}"}\n`);
    if (extraMachO) makeExec(join(dir, "bin/rogue"), "MACHO_ROGUE\n");
    const packed = join(assets, archive);
    const tar = spawnSync("tar", ["-czf", packed, "-C", stage, top], { encoding: "utf8" });
    assert.equal(tar.status, 0, tar.stderr);
    const digest = createHash("sha256").update(readFileSync(packed)).digest("hex");
    writeFileSync(`${packed}.sha256`, `${digest}  ${archive}\n`);
  }

  makeExec(join(bin, "uname"), "#!/bin/sh\nif [ \"$1\" = -s ]; then echo Darwin; else /usr/bin/uname \"$@\"; fi\n");
  makeExec(
    join(bin, "codesign"),
    `#!/bin/sh\nif [ "$1" = -dv ]; then echo "flags=0x10000(runtime) TeamIdentifier=${TEAM} Timestamp=now" >&2; fi\nexit 0\n`,
  );
  makeExec(
    join(bin, "file"),
    `#!/usr/bin/env bash
has_e=0
for arg in "$@"; do
  if [ "$arg" = -E ]; then has_e=1; fi
done
if [ "$has_e" != 1 ]; then echo "missing -E" >&2; exit 2; fi
target="\${@: -1}"
case "$target" in
  */bin/rogue)
    if [ "${failFile ? "1" : "0"}" = 1 ]; then exit 1; fi
    echo "Mach-O 64-bit executable arm64"
    ;;
  */bin/ardia|*/bin/ardia-core|*/bin/ardia-libc.so|*/libexec/esbuild)
    echo "Mach-O 64-bit executable arm64"
    ;;
  *)
    if [ "${failFile ? "1" : "0"}" = 1 ]; then exit 1; fi
    echo "ASCII text"
    ;;
esac
`,
  );
  if (failFind) {
    makeExec(join(bin, "find"), "#!/bin/sh\nfor a in \"$@\"; do [ \"$a\" = -print0 ] && exit 1; done\nexec /usr/bin/find \"$@\"\n");
  }

  return spawnSync("bash", [script, "--check", assets, VERSION], {
    encoding: "utf8",
    env: { ...process.env, APPLE_TEAM_ID: TEAM, PATH: `${bin}:${process.env.PATH}` },
  });
}

test("cli-sign-macos.sh allows the four expected Mach-Os and rejects extras or scan errors", () => {
  const ok = runCheck();
  assert.equal(ok.status, 0, ok.stdout + ok.stderr);

  const extra = runCheck({ extraMachO: true });
  assert.equal(extra.status, 1, extra.stdout + extra.stderr);
  assert.match(extra.stderr, /unexpected Mach-O bin\/rogue/);

  const badFile = runCheck({ failFile: true });
  assert.equal(badFile.status, 1, badFile.stdout + badFile.stderr);
  assert.match(badFile.stderr, /could not inspect/);

  const badFind = runCheck({ failFind: true });
  assert.equal(badFind.status, 1, badFind.stdout + badFind.stderr);
  assert.match(badFind.stderr, /could not enumerate files/);
});
