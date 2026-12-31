import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { cpSync, mkdirSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { testFolder } from "../lib/test-folder.mjs";

const script = fileURLToPath(new URL("cli-check-build.sh", import.meta.url));
const VERSION = "7.7.7";
const MACHINES = { "windows-x64": 0x8664, "windows-arm64": 0xaa64 };
const manifest = { manifest: 3, id: "cli", version: VERSION, contributes: { programs: [{ name: "ardia", path: "bin/ardia.exe" }] } };

function program(machine, body) {
  const head = Buffer.from("#!/bin/sh\n#\n#".padEnd(60, "-"));
  const text = Buffer.from(`\n${body}\nexit\n`);
  const offset = Buffer.alloc(4);
  offset.writeUInt32LE(head.length + 4 + text.length);
  const pe = Buffer.from("PE\0\0\0\0");
  pe.writeUInt16LE(machine, 4);
  return Buffer.concat([head, offset, text, pe]);
}

function put(file, content) {
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, content, { mode: 0o755 });
}

function build({ platform = "windows-x64", target = platform, ardia = MACHINES[platform], esbuild = MACHINES[platform], answer = "2", leaves = false, standalone = `ardia-cli-${VERSION}`, json = manifest, extra = [], change = () => {}, after = () => {} } = {}) {
  const work = testFolder("cli-check-build-");
  const out = join(work, "out");
  const cli = join(out, "cli");
  put(join(cli, "bin/ardia.exe"), program(ardia, `case "$*" in
  --version) echo "ardia ${VERSION}" ;;
  "computer refresh") ;;
  *" script -e return 1 + 1") mkdir -p "$ARDIA_DATA_DIR/Browse"; : >"$ARDIA_DATA_DIR/Browse/s.json"; echo "${answer}" ;;
  *" close") ${leaves ? ":" : 'rm "$ARDIA_DATA_DIR/Browse/s.json"'} ;;
  *) exit 9 ;;
esac`));
  put(join(cli, "libexec/esbuild.exe"), program(esbuild, "echo 0.28.2"));
  put(join(cli, "plugin.json"), JSON.stringify(json, null, 2));
  const stage = join(work, "stage");
  cpSync(cli, join(stage, "cli"), { recursive: true });
  cpSync(cli, join(stage, standalone), { recursive: true });
  change({ stage, standalone: join(stage, standalone), plugin: join(stage, "cli") });
  for (const [name, top] of [["cli-plugin", "cli"], ["ardia-cli", standalone]]) {
    const file = `${name}-${VERSION}-${platform}.tar.gz`;
    const packed = spawnSync("tar", ["-czf", join(out, file), "-C", stage, top, ...(top === "cli" ? [] : extra)], { encoding: "utf8", env: { ...process.env, COPYFILE_DISABLE: "1" } });
    assert.equal(packed.status, 0, packed.stderr);
    writeFileSync(join(out, `${file}.sha256`), `${createHash("sha256").update(readFileSync(join(out, file))).digest("hex")}  ${file}\n`);
  }
  after(out);
  put(join(work, "bin/uname"), '#!/bin/sh\ncase "$1" in -s) echo MINGW64_NT-10.0-26100 ;; -m) echo x86_64 ;; esac\n');
  put(join(work, "bin/sleep"), "#!/bin/sh\n");
  const summary = join(work, "summary");
  const env = { ...process.env, PATH: `${join(work, "bin")}:${process.env.PATH}`, ARDIA_CLI_PLATFORM: target, GITHUB_STEP_SUMMARY: summary };
  const run = spawnSync("bash", [script, out, VERSION], { encoding: "utf8", env });
  return { status: run.status, text: run.stdout + run.stderr, summary };
}

for (const platform of Object.keys(MACHINES)) {
  test(`a complete ${platform} build passes, even where Git Bash says x86_64`, () => {
    const { status, text, summary } = build({ platform });
    assert.equal(status, 0, text);
    assert.match(readFileSync(summary, "utf8"), new RegExp(`^- ${platform}: .*bin/ardia\\.exe +\\d+ bytes`));
  });
}

const refused = {
  "no named platform": [{ target: "" }, /Set ARDIA_CLI_PLATFORM/],
  "an unknown platform": [{ target: "linux-x64" }, /Set ARDIA_CLI_PLATFORM/],
  "an x64 ardia in the arm64 build": [{ platform: "windows-arm64", ardia: MACHINES["windows-x64"] }, /ardia\.exe isn't a Windows program for windows-arm64/],
  "an arm64 esbuild in the x64 build": [{ esbuild: MACHINES["windows-arm64"] }, /esbuild\.exe isn't a Windows program for windows-x64/],
  "a manifest that runs bin/ardia": [{ json: { ...manifest, contributes: { programs: [{ name: "ardia", path: "bin/ardia" }] } } }, /packed plugin\.json isn't manifest 3/],
  "programs that aren't a list": [{ json: { ...manifest, contributes: { programs: { name: "ardia", path: "bin/ardia.exe" } } } }, /packed plugin\.json isn't manifest 3/],
  "a link in the plugin folder": [{ change: ({ plugin }) => symlinkSync("ardia.exe", join(plugin, "bin/link")) }, /has 1 links/],
  "a link in the standalone command": [{ change: ({ standalone }) => symlinkSync("ardia.exe", join(standalone, "bin/link")) }, /ardia-cli-7\.7\.7-windows-x64\.tar\.gz has 1 links/],
  "a standalone command without esbuild": [{ change: ({ standalone }) => rmSync(join(standalone, "libexec/esbuild.exe")) }, /has no ardia-cli-7\.7\.7\/libexec\/esbuild\.exe/],
  "a standalone command under another folder": [{ standalone: "ardia-cli-7.7.6" }, /has files outside ardia-cli-7\.7\.7\//],
  "a second folder that differs only where the version has dots": [{ extra: ["ardia-cli-7x7x7"], change: ({ stage }) => put(join(stage, "ardia-cli-7x7x7/stray"), "stray") }, /ardia-cli-7\.7\.7-windows-x64\.tar\.gz has files outside ardia-cli-7\.7\.7\//],
  "another ardia.exe in the tarball": [{ change: ({ plugin }) => put(join(plugin, "bin/ardia.exe"), "other") }, /packs another bin\/ardia\.exe/],
  "a missing standalone tarball": [{ after: (out) => rmSync(join(out, `ardia-cli-${VERSION}-windows-x64.tar.gz`)) }, /ardia-cli-7\.7\.7-windows-x64\.tar\.gz is missing/],
  "a missing checksum": [{ after: (out) => rmSync(join(out, `cli-plugin-${VERSION}-windows-x64.tar.gz.sha256`)) }, /cli-plugin-7\.7\.7-windows-x64\.tar\.gz\.sha256 is missing/],
  "a checksum of other bytes": [{ after: (out) => writeFileSync(join(out, `ardia-cli-${VERSION}-windows-x64.tar.gz.sha256`), `${"0".repeat(64)}  ardia-cli-${VERSION}-windows-x64.tar.gz\n`) }, /FAILED/],
  "a script that answers wrong": [{ answer: "3" }, /answered '3', not 2/],
  "a session that stays behind": [{ leaves: true }, /left files behind/],
};
for (const [name, [options, message]] of Object.entries(refused)) {
  test(`the Windows check refuses ${name}`, () => {
    const { status, text } = build(options);
    assert.notEqual(status, 0, text);
    assert.match(text, message);
  });
}
