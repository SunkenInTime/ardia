import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { cpSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { basename, dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { workflows } from "../ci/workflows.mjs";
import { testFolder } from "../lib/test-folder.mjs";

const root = fileURLToPath(new URL("../..", import.meta.url));
const VERSION = "9.8.7";
const repo = /^REPO="(.+)"$/m.exec(readFileSync(join(root, "scripts/lib/releases.sh"), "utf8"))[1];
const steps = workflows["release-plugins"].jobs.publish.steps.filter((step) => step.run);

function release() {
  const dir = testFolder("cli-release-pin-");
  const write = (path, body, mode = 0o644) => {
    mkdirSync(dirname(join(dir, path)), { recursive: true });
    writeFileSync(join(dir, path), body, { mode });
  };
  for (const folder of ["plugins", "packaging"]) {
    mkdirSync(join(dir, folder, "cli"), { recursive: true });
    cpSync(join(root, folder, "cli/install.sh"), join(dir, folder, "cli/install.sh"));
  }
  write("cli/plugin.json", JSON.stringify({ manifest: 3, id: "cli", version: VERSION }));
  write(`ardia-cli-${VERSION}/bin/ardia`, "#!/bin/sh\n", 0o755);
  mkdirSync(join(dir, "assets"));
  for (const platform of ["macos-arm64", "linux-x64", "linux-arm64", "windows-x64", "windows-arm64"]) {
    for (const [name, top] of [["cli-plugin", "cli"], ["ardia-cli", `ardia-cli-${VERSION}`]]) {
      const file = `${name}-${VERSION}-${platform}.tar.gz`;
      execFileSync("tar", ["-czf", join("assets", file), top], { cwd: dir, env: { ...process.env, COPYFILE_DISABLE: "1" } });
      write(`assets/${file}.sha256`, execFileSync("sha256sum", [file], { cwd: join(dir, "assets") }));
    }
  }
  write("bin/gh", '#!/bin/sh\nprintf "%s\\n" "$@" > "$GH_LOG"\n', 0o755);
  const env = { ...process.env, PATH: `${join(dir, "bin")}:${process.env.PATH}`, GH_LOG: join(dir, "gh.log"), GITHUB_REPOSITORY: repo, GITHUB_SHA: "a".repeat(40), VERSION };
  for (const { name, run } of steps) {
    const result = spawnSync("bash", ["-e", "-c", run], { cwd: dir, encoding: "utf8", env });
    assert.equal(result.status, 0, `${name}: ${result.stdout}${result.stderr}`);
  }
  const [, , tag, ...rest] = readFileSync(join(dir, "gh.log"), "utf8").trim().split("\n");
  return { dir, tag, published: rest.filter((path) => path.startsWith("assets/")).map((path) => basename(path)) };
}

test("the pin names the release the workflow published: its repo, its tag and its files", () => {
  const { dir, tag, published } = release();
  const pin = join(dir, "pin.json");
  const synced = join(dir, "packaging/cli/install.sh");
  cpSync(join(root, "spec/data/official-plugins.json"), pin);
  const args = ["-I", join(root, "scripts/release/official-plugins.py"), "--pin", pin, "--from", join(dir, "assets"), "pin", "--write-installer", synced, "cli", VERSION];
  const result = spawnSync("python3", args, { encoding: "utf8" });
  assert.equal(result.status, 0, result.stderr);
  const cli = JSON.parse(readFileSync(pin, "utf8")).plugins.find(({ name }) => name === "cli");
  assert.equal(cli.release, `https://github.com/${repo}/releases/download/${tag}`);
  for (const cpu of ["x64", "arm64"]) {
    assert.equal(cli.artifacts[`windows-${cpu}`]?.file, `cli-plugin-${VERSION}-windows-${cpu}.tar.gz`);
    assert.equal(cli.artifacts[`windows-${cpu}-standalone`]?.file, `ardia-cli-${VERSION}-windows-${cpu}.tar.gz`);
  }
  for (const { file } of Object.values(cli.artifacts)) assert.ok(published.includes(file), `${file} is in the release: ${published.join(" ")}`);
  assert.equal(readFileSync(synced, "utf8"), readFileSync(join(dir, "assets/install.sh"), "utf8"));
});

test("the release publishes the installer's source, not the older copy Linux packages carry", () => {
  const { dir } = release();
  const source = readFileSync(join(root, "plugins/cli/install.sh"), "utf8");
  assert.equal(readFileSync(join(dir, "assets/install.sh"), "utf8"), source.replace(/^repo=.*$/m, `repo=${repo}`));
  const inUse = /^in_use\(\) \{\n[\s\S]*?^\}$/m.exec(source)[0];
  assert.doesNotMatch(inUse, /\brm\b/, "pruning only reads leases: a deleted one may just have been taken by a running ardia");
});
