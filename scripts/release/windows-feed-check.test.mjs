import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { createPublicKey, generateKeyPairSync, sign } from "node:crypto";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { DEFAULT_PUBLIC_KEY, windowsEnvelope } from "../build/windows/sign-update.mjs";
import { checkWindowsFeed, isAppVersion, parseWindowsManifest, verifyWindowsManifest, WindowsFeedError } from "./windows-feed-check.mjs";

const SCRIPT = fileURLToPath(new URL("./windows-feed-check.mjs", import.meta.url));
const VECTORS = JSON.parse(readFileSync(new URL("../../crates/import-core/tests/update-vectors.json", import.meta.url), "utf8"));
const SPKI_PREFIX = Buffer.from("302a300506032b6570032100", "hex");
const PUBLISHED = "https://github.com/ardia-browser/ardia/releases/download/";

function pemOf(rawHex) {
  return createPublicKey({ key: Buffer.concat([SPKI_PREFIX, Buffer.from(rawHex, "hex")]), format: "der", type: "spki" }).export({ type: "spki", format: "pem" });
}

function outcomeOf(run, cpu, currentBuild) {
  try {
    const parsed = run();
    const installer = parsed.installers[cpu];
    if (!installer) return { error: "kind" };
    if (currentBuild !== undefined && parsed.build <= currentBuild) return { error: "notNewer" };
    return { version: parsed.version, build: parsed.build, url: installer.url, sha256: installer.sha256, bytes: installer.bytes };
  } catch (error) {
    if (!(error instanceof WindowsFeedError)) throw error;
    return { error: error.code };
  }
}

function releaseKey() {
  const { privateKey, publicKey } = generateKeyPairSync("ed25519");
  return { privateKey, publicPem: publicKey.export({ type: "spki", format: "pem" }) };
}

function manifestOf({ version = "0.2.52", build = 7500, cpus = ["x64", "arm64"], extra = {} } = {}) {
  const manifest = { version, build, ...extra };
  for (const cpu of cpus) {
    manifest[cpu] = { url: `${PUBLISHED}v${version}/Ardia-${version}-windows-${cpu}-setup.exe`, sha256: "a".repeat(64), bytes: 180000000 };
  }
  return Buffer.from(`${JSON.stringify(manifest)}\n`);
}

function feedOf(key, manifest) {
  return windowsEnvelope(manifest, sign(null, manifest, key.privateKey));
}

const refusal = (code) => (error) => error instanceof WindowsFeedError && error.code === code;

test("the feed check agrees with update-core on every shared Windows vector", () => {
  assert.ok(VECTORS.windows.length > 60);
  for (const vector of VECTORS.windows) {
    const manifest = Buffer.from(vector.manifest, "utf8");
    const signature = Buffer.from(vector.signature, "hex");
    const parsed = outcomeOf(() => parseWindowsManifest(manifest, vector.publishedUnder), vector.cpu);
    assert.deepEqual(parsed, vector.parse, `parse: ${vector.name}`);
    const verified = outcomeOf(() => verifyWindowsManifest(pemOf(vector.publicKey), manifest, signature, vector.publishedUnder), vector.cpu, vector.currentBuild);
    assert.deepEqual(verified, vector.outcome, `verify: ${vector.name}`);
  }
});

test("a feed signed by the release key with a whole manifest passes and says its version and build", () => {
  const key = releaseKey();
  const parsed = checkWindowsFeed(feedOf(key, manifestOf()), { publicKey: key.publicPem, channel: "stable" });
  assert.equal(parsed.version, "0.2.52");
  assert.equal(parsed.build, 7500);
  assert.deepEqual(Object.keys(parsed.installers), ["x64", "arm64"]);
});

test("a feed another key signed, or one changed after signing, is refused whatever build it claims", () => {
  const key = releaseKey();
  const forger = releaseKey();
  assert.throws(() => checkWindowsFeed(feedOf(forger, manifestOf({ build: 999999 })), { publicKey: key.publicPem }), refusal("signature"));
  const honest = feedOf(key, manifestOf());
  const tampered = Buffer.from(honest.toString("latin1").replace("7500", "7600"), "latin1");
  assert.throws(() => checkWindowsFeed(tampered, { publicKey: key.publicPem }), refusal("signature"));
  const flipped = Buffer.from(honest);
  flipped[30] ^= 1;
  assert.throws(() => checkWindowsFeed(flipped, { publicKey: key.publicPem }), refusal("signature"));
});

test("a signed manifest that installed apps would refuse is refused too, not only its build", () => {
  const key = releaseKey();
  const refused = [
    ["an unknown key", manifestOf({ extra: { channel: "stable" } }), "manifest"],
    ["no installer", manifestOf({ cpus: [] }), "kind"],
    ["a version installed apps refuse", manifestOf({ version: "v0.2.52" }), "manifest"],
    ["a build that isn't a whole number", Buffer.from(manifestOf().toString().replace('"build":7500', '"build":7500.5')), "manifest"],
    ["a build as a string", Buffer.from(manifestOf().toString().replace('"build":7500', '"build":"7500"')), "manifest"],
    ["an installer off GitHub", Buffer.from(manifestOf().toString().replace(PUBLISHED, "https://example.com/")), "manifest"],
    ["an uppercase sha256", Buffer.from(manifestOf().toString().replace("a".repeat(64), "A".repeat(64))), "manifest"],
    ["a manifest that isn't JSON", Buffer.from("<html>404</html>"), "manifest"],
  ];
  for (const [what, manifest, code] of refused) {
    assert.throws(() => checkWindowsFeed(feedOf(key, manifest), { publicKey: key.publicPem }), refusal(code), what);
  }
});

test("a feed's version must be one installed apps can compare, as update-core's Version::parse reads it", () => {
  for (const { version } of VECTORS.versions.valid) assert.ok(isAppVersion(version), version);
  for (const version of VECTORS.versions.ascending) assert.ok(isAppVersion(version), version);
  for (const { version } of VECTORS.versions.invalid) assert.ok(!isAppVersion(version), JSON.stringify(version));
  const key = releaseKey();
  for (const version of ["1", "0.2.1000000000", "0.2.52-beta.1", "0.2.52-nightly.1000000000"]) {
    assert.throws(() => checkWindowsFeed(feedOf(key, manifestOf({ version })), { publicKey: key.publicPem }), refusal("version"), version);
  }
});

test("a stable feed carrying a nightly is refused while the nightly feed may carry it", () => {
  const key = releaseKey();
  const feed = feedOf(key, manifestOf({ version: "0.2.53-nightly.1" }));
  assert.throws(() => checkWindowsFeed(feed, { publicKey: key.publicPem, channel: "stable" }), refusal("channel"));
  assert.equal(checkWindowsFeed(feed, { publicKey: key.publicPem, channel: "nightly" }).version, "0.2.53-nightly.1");
});

test("anything that isn't an envelope is refused before its signature is read", () => {
  const key = releaseKey();
  for (const bytes of [Buffer.alloc(0), Buffer.from("not an envelope"), Buffer.from("ardia-windows-update 1\n"), manifestOf()]) {
    assert.throws(() => checkWindowsFeed(bytes, { publicKey: key.publicPem }), refusal("envelope"));
  }
});

test("the command line checks against the pinned release key unless told otherwise", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "windows feed check "));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const key = releaseKey();
  const keyPath = join(dir, "test key.pem");
  writeFileSync(keyPath, key.publicPem);
  const feedPath = join(dir, "windows-update-stable.feed");
  writeFileSync(feedPath, feedOf(key, manifestOf()));
  assert.equal(execFileSync("node", [SCRIPT, feedPath, "--key", keyPath, "--channel", "stable"], { encoding: "utf8" }), "0.2.52 7500\n");
  const pinned = spawnSync("node", [SCRIPT, feedPath], { encoding: "utf8" });
  assert.equal(pinned.status, 1);
  assert.match(pinned.stderr, /signature doesn't verify against the release key/);
  assert.notEqual(readFileSync(DEFAULT_PUBLIC_KEY, "utf8"), key.publicPem);
  assert.equal(spawnSync("node", [SCRIPT, feedPath, "--channel", "beta"], { encoding: "utf8" }).status, 64);
});
