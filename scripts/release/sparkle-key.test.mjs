import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { writeFileSync, readFileSync, existsSync, mkdirSync, chmodSync } from "node:fs";
import { join, dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";
import { testFolder } from "../lib/test-folder.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, "../..");
const lib = join(here, "lib.sh");
const dir = testFolder("sparkle-key-");
const guard = (env) =>
  spawnSync("bash", ["-c", `. ${JSON.stringify(lib)}; sparkle_key_file_ok "\${SPARKLE_KEY_FILE:-}"`], {
    encoding: "utf8",
    env: { PATH: process.env.PATH, ...env },
  });

test("the release scripts take the Sparkle key from a file, never from the login keychain", () => {
  const unset = guard({});
  assert.notEqual(unset.status, 0);
  assert.match(unset.stderr, /set SPARKLE_KEY_FILE/);
  assert.match(unset.stderr, /never read the login keychain/);
  const missing = guard({ SPARKLE_KEY_FILE: join(dir, "missing") });
  assert.notEqual(missing.status, 0);
  assert.match(missing.stderr, /missing or empty/);
  writeFileSync(join(dir, "empty"), "");
  assert.notEqual(guard({ SPARKLE_KEY_FILE: join(dir, "empty") }).status, 0);
  writeFileSync(join(dir, "key"), "a".repeat(44));
  const good = guard({ SPARKLE_KEY_FILE: join(dir, "key") });
  assert.equal(good.status, 0, good.stderr);
});

test("appcast.sh stops before generate_appcast runs when its key file is missing", () => {
  const sparkle = join(dir, "sparkle");
  mkdirSync(sparkle, { recursive: true });
  const ran = join(dir, "generate_appcast-ran");
  writeFileSync(join(sparkle, "generate_appcast"), `#!/bin/sh\ntouch ${JSON.stringify(ran)}\n`);
  chmodSync(join(sparkle, "generate_appcast"), 0o755);
  const dist = join(dir, "dist");
  mkdirSync(dist, { recursive: true });
  writeFileSync(join(dist, "Ardia-0.3.1.zip"), "zip");
  writeFileSync(join(dir, "body.md"), "Notes.\n");
  writeFileSync(join(dir, "base.xml"), "");
  const result = spawnSync("bash", [join(here, "appcast.sh"), dist, "0.3.1", "Headline", join(dir, "body.md"), join(dir, "base.xml")], {
    encoding: "utf8",
    env: { ...process.env, SPARKLE_BIN: sparkle, SPARKLE_KEY_FILE: join(dir, "no-such-key"), APPCAST_DELTAS: "0" },
  });
  assert.notEqual(result.status, 0, result.stdout);
  assert.match(result.stderr, /SPARKLE_KEY_FILE .* is missing or empty/);
  assert.ok(!existsSync(ran), "generate_appcast ran without a key file");
});

test("no script runs a Sparkle tool that can reach the login keychain", () => {
  const found = spawnSync("git", ["-C", root, "grep", "-n", "-I", "-E", "generate_keys|sign_update|generate_appcast", "--", ".", ":!*.md", ":!*.mp4", ":!*.wav", ":!*.png", ":!*.jpg", ":!docs", ":!scripts/release/sparkle-key.test.mjs"], { encoding: "utf8" });
  assert.ok(found.status === 0 || found.status === 1, found.stderr);
  const problems = [];
  for (const hit of found.stdout.split("\n").filter(Boolean)) {
    const [file, number, ...rest] = hit.split(":");
    const line = rest.join(":");
    const at = `${file}:${number}`;
    if (/\bgenerate_keys\b|\bsign_update\b/.test(line)) problems.push(`${at} runs a Sparkle tool that reads the login keychain: ${line.trim()}`);
    if (/\/generate_appcast("\s|\s+-)/.test(line) && !/--ed-key-file\s|(^|\s)-f\s/.test(line)) problems.push(`${at} runs generate_appcast without --ed-key-file: ${line.trim()}`);
  }
  assert.deepEqual(problems, []);
  const release = readFileSync(join(root, "scripts/release/release.sh"), "utf8");
  assert.match(release, /sparkle_key_file_ok "\$sparkle_key_file"/, "release.sh checks its key file before it signs");
});
