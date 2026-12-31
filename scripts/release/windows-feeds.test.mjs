import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { generateKeyPairSync, sign } from "node:crypto";
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const LIBRARY = fileURLToPath(new URL("./windows-feeds.sh", import.meta.url));
const MAGIC = Buffer.from("ardia-windows-update 1\n");
const PUBLISHED = "https://github.com/ardia-browser/ardia/releases/download/";
const RELEASE_KEY = generateKeyPairSync("ed25519");
const OTHER_KEY = generateKeyPairSync("ed25519");

function manifest(build, version, extra = {}) {
  const installers = {};
  for (const cpu of ["x64", "arm64"]) {
    installers[cpu] = { url: `${PUBLISHED}v${version}/Ardia-${version}-windows-${cpu}-setup.exe`, sha256: "c".repeat(64), bytes: 180000000 };
  }
  return Buffer.from(`${JSON.stringify({ version, build, ...installers, ...extra })}\n`);
}

function envelope(build, version = "0.2.52", { key = RELEASE_KEY, extra = {} } = {}) {
  const signed = manifest(build, version, extra);
  return Buffer.concat([MAGIC, sign(null, signed, key.privateKey), signed]);
}

function world(t) {
  const root = mkdtempSync(join(tmpdir(), "windows feeds "));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const dirs = {
    temp: join(root, "temp dir"),
    dist: join(root, "release dist", "0.2.52"),
    releases: join(root, "github releases"),
    bin: join(root, "fake bin"),
    log: join(root, "gh calls.log"),
  };
  for (const dir of [dirs.temp, join(dirs.dist, "windows"), join(dirs.releases, "v0.2.51"), dirs.bin]) mkdirSync(dir, { recursive: true });
  dirs.key = join(root, "release key.pem");
  writeFileSync(dirs.key, RELEASE_KEY.publicKey.export({ type: "spki", format: "pem" }));
  writeFileSync(
    join(dirs.bin, "gh"),
    `#!/usr/bin/env bash
printf '%s\\0' "$@" >> "$GH_LOG"; printf '\\n' >> "$GH_LOG"
verb="$2"; tag="$3"; shift 3
case "$verb" in
  view) if [ "$tag" = -R ]; then echo "$LATEST_TAG"; else ls "$RELEASES/$tag"; fi ;;
  upload)
    mkdir -p "$RELEASES/$tag"
    while [ $# -gt 0 ]; do case "$1" in -R) shift ;; --clobber) ;; *)
      if [ -n "$FAIL_UPLOAD" ] && [ "\${1##*/}" = "$FAIL_UPLOAD" ]; then rm -f "$RELEASES/$tag/$FAIL_UPLOAD"; exit 1; fi
      cp "$1" "$RELEASES/$tag/"
      if [ -n "$FAIL_AFTER_UPLOAD" ] && [ "\${1##*/}" = "$FAIL_AFTER_UPLOAD" ]; then exit 1; fi ;; esac; shift; done ;;
  download)
    pattern=""; dir=""; out=""
    while [ $# -gt 0 ]; do case "$1" in -p) pattern="$2"; shift ;; -D) dir="$2"; shift ;; -O) out="$2"; shift ;; esac; shift; done
    [ -f "$RELEASES/$tag/$pattern" ] || exit 1
    if [ -n "$out" ]; then cp "$RELEASES/$tag/$pattern" "$out"
    elif [ -n "$CORRUPT_READBACK" ] && [ "\${dir##*/}" = live-feed ]; then printf 'other' > "$dir/$pattern"
    else cp "$RELEASES/$tag/$pattern" "$dir/$pattern"; fi ;;
esac
`,
  );
  chmodSync(join(dirs.bin, "gh"), 0o755);
  return dirs;
}

function run(dirs, { channel, build, corruptReadback = false, pinnedKey = false }) {
  const work = join(dirs.temp, "ac-publish.XXXX work");
  mkdirSync(work, { recursive: true });
  const windows = join(dirs.dist, "windows");
  writeFileSync(join(windows, "windows-update.feed"), envelope(build));
  const script = `set -euo pipefail
die() { echo "error: $*" >&2; exit 1; }
. "$LIBRARY"
assets=()
plan_windows_feeds
for item in \${assets[@]+"\${assets[@]}"}; do printf 'asset\\t%s\\n' "$item"; done
for item in \${windows_nightly_feed[@]+"\${windows_nightly_feed[@]}"}; do printf 'nightly\\t%s\\n' "$item"; done
if [ "$channel" = stable ]; then
  gh release upload "v$version" -R "$REPO" --clobber \${assets[@]+"\${assets[@]}"}
elif [ \${#windows_nightly_feed[@]} -gt 0 ]; then
  gh release upload "$stable_tag" -R "$REPO" --clobber "\${windows_nightly_feed[@]}"
fi
check_windows_feeds
printf 'live\\t%s\\n' "$windows_feeds_live"
`;
  return execFileSync("bash", ["-c", script], {
    encoding: "utf8",
    env: {
      ...process.env,
      ...ghEnv(dirs),
      TMPDIR: dirs.temp,
      LIBRARY,
      CORRUPT_READBACK: corruptReadback ? "1" : "",
      REPO: "ardia-browser/ardia",
      work,
      windows,
      stable_tag: "v0.2.51",
      version: "0.2.52",
      channel,
      windows_feed_build: String(build),
      ...(pinnedKey ? {} : { windows_update_key: dirs.key }),
    },
  });
}

function ghEnv(dirs) {
  return { PATH: `${dirs.bin}:${process.env.PATH}`, GH_LOG: dirs.log, RELEASES: dirs.releases };
}

function restore(dirs, output, header) {
  const failure = output.split("\n").find((line) => line.startsWith(header));
  assert.ok(failure, output);
  const command = failure.slice(failure.indexOf("put it back: ") + "put it back: ".length, -1);
  writeFileSync(dirs.log, "");
  execFileSync("bash", ["-c", command], { env: { ...process.env, ...ghEnv(dirs) } });
  return readFileSync(dirs.log, "utf8")
    .split("\n")
    .filter(Boolean)
    .map((line) => line.split("\0").filter(Boolean));
}

function lines(output, kind) {
  return output
    .split("\n")
    .filter((line) => line.startsWith(`${kind}\t`))
    .map((line) => line.slice(kind.length + 1));
}

test("feeds whose paths hold spaces are planned, uploaded and read back whole", (t) => {
  const dirs = world(t);
  writeFileSync(join(dirs.releases, "v0.2.51", "windows-update-nightly.feed"), envelope(7600, "0.2.52-nightly.1"));
  writeFileSync(join(dirs.releases, "v0.2.51", "windows-update-stable.feed"), envelope(7000, "0.2.51"));
  const output = run(dirs, { channel: "stable", build: 7500 });
  const assets = lines(output, "asset");
  assert.equal(assets.length, 2);
  for (const asset of assets) assert.ok(asset.includes("temp dir") && asset.includes("work/windows-update-"), asset);
  assert.match(output, /note: the live windows-update-nightly\.feed \(build 7600\) carries over/);
  assert.match(output, /PASS  v0\.2\.52 serves the windows-update-stable\.feed just published/);
  assert.match(output, /PASS  v0\.2\.52 serves the windows-update-nightly\.feed just published/);
  assert.deepEqual(lines(output, "live"), ["1"]);
  assert.deepEqual(readFileSync(join(dirs.releases, "v0.2.52", "windows-update-nightly.feed")), envelope(7600, "0.2.52-nightly.1"));
});

for (const [channel, name] of [["nightly", "windows-update-nightly.feed"], ["stable", "windows-update-stable.feed"]]) {
  test(`a ${channel} whose build isn't above the live ${name} stops before anything uploads (#20274)`, (t) => {
    const dirs = world(t);
    writeFileSync(join(dirs.releases, "v0.2.51", name), envelope(12919, "0.2.51"));
    for (const build of [178, 12919]) {
      assert.throws(
        () => run(dirs, { channel, build }),
        (error) => new RegExp(`v0\\.2\\.51's ${name.replaceAll(".", "\\.")} is at build 12919 and 0\\.2\\.52 is build ${build}, so installed Windows apps would never update`).test(String(error.stderr)),
      );
    }
    assert.doesNotMatch(readFileSync(dirs.log, "utf8"), /release\0upload/);
    assert.match(run(dirs, { channel, build: 15001 }), new RegExp(`serves the ${name.replaceAll(".", "\\.")} just published`));
  });
}

test("publishing a nightly again leaves the feed that already offers it", (t) => {
  const dirs = world(t);
  writeFileSync(join(dirs.releases, "v0.2.51", "windows-update-nightly.feed"), envelope(7500));
  const output = run(dirs, { channel: "nightly", build: 7500 });
  assert.match(output, /note: the live Windows nightly feed already offers 0\.2\.52 \(build 7500\), so it stays/);
  assert.deepEqual(lines(output, "nightly"), []);
});

test("a feed that reads back wrong prints a restore command that survives spaces in TMPDIR and RELEASE_DIST", (t) => {
  const dirs = world(t);
  writeFileSync(join(dirs.releases, "v0.2.51", "windows-update-nightly.feed"), envelope(7400, "0.2.52-nightly.1"));
  const output = run(dirs, { channel: "nightly", build: 7500, corruptReadback: true });
  assert.equal(lines(output, "nightly").length, 1);
  assert.deepEqual(lines(output, "live"), ["0"]);
  const calls = restore(dirs, output, "FAIL  v0.2.51 serves the windows-update-nightly.feed");
  const kept = join(dirs.temp, "windows-update-nightly.feed");
  assert.deepEqual(readFileSync(kept), envelope(7500));
  assert.deepEqual(calls, [["release", "upload", "v0.2.51", "-R", "ardia-browser/ardia", "--clobber", kept]]);
});

test("a carried-over feed that reads back wrong is restored from the release it came from", (t) => {
  const dirs = world(t);
  writeFileSync(join(dirs.releases, "v0.2.51", "windows-update-nightly.feed"), envelope(7600, "0.2.52-nightly.1"));
  const output = run(dirs, { channel: "stable", build: 7500, corruptReadback: true });
  const calls = restore(dirs, output, "FAIL  v0.2.52 serves the windows-update-nightly.feed");
  const kept = join(dirs.temp, "windows-update-nightly.feed");
  assert.deepEqual(readFileSync(kept), envelope(7600, "0.2.52-nightly.1"));
  assert.deepEqual(calls[0].slice(0, 3), ["release", "download", "v0.2.51"]);
  assert.deepEqual(calls.at(-1), ["release", "upload", "v0.2.52", "-R", "ardia-browser/ardia", "--clobber", kept]);
});

test("a listed live feed that isn't a signed envelope stops a publish whatever its channel", (t) => {
  const dirs = world(t);
  writeFileSync(join(dirs.releases, "v0.2.51", "windows-update-stable.feed"), "not an envelope");
  writeFileSync(join(dirs.releases, "v0.2.51", "windows-update-nightly.feed"), envelope(7400, "0.2.52-nightly.1"));
  assert.throws(
    () => run(dirs, { channel: "nightly", build: 7500 }),
    (error) => /v0\.2\.51's windows-update-stable\.feed isn't a Windows update envelope the release key signed/.test(String(error.stderr)),
  );
});

function refusesLiveFeed(dirs, name, why, options = { channel: "stable", build: 7500 }) {
  assert.throws(
    () => run(dirs, options),
    (error) => {
      const stderr = String(error.stderr);
      return new RegExp(`v0\\.2\\.51's ${name.replaceAll(".", "\\.")} isn't a Windows update envelope the release key signed`).test(stderr) && why.test(stderr);
    },
  );
  assert.throws(() => readFileSync(join(dirs.releases, "v0.2.52", name)), /ENOENT/, "nothing was published");
}

test("a live feed another key signed stops a publish instead of being carried over or compared by its build", (t) => {
  const dirs = world(t);
  writeFileSync(join(dirs.releases, "v0.2.51", "windows-update-nightly.feed"), envelope(9999, "0.2.52-nightly.9", { key: OTHER_KEY }));
  refusesLiveFeed(dirs, "windows-update-nightly.feed", /signature doesn't verify against the release key/);
});

test("a live feed whose signed bytes changed after signing stops a publish", (t) => {
  const dirs = world(t);
  const tampered = Buffer.from(envelope(7000, "0.2.51").toString("latin1").replace('"build":7000', '"build":9000'), "latin1");
  writeFileSync(join(dirs.releases, "v0.2.51", "windows-update-stable.feed"), tampered);
  refusesLiveFeed(dirs, "windows-update-stable.feed", /signature doesn't verify/, { channel: "nightly", build: 7500 });
});

test("a signed live feed whose manifest installed apps would refuse stops a publish", (t) => {
  const dirs = world(t);
  writeFileSync(join(dirs.releases, "v0.2.51", "windows-update-nightly.feed"), envelope(7600, "0.2.52-nightly.1", { extra: { x64: { url: "https://example.com/Ardia.exe", sha256: "c".repeat(64), bytes: 1 } } }));
  refusesLiveFeed(dirs, "windows-update-nightly.feed", /x64 installer URL https:\/\/example\.com\/Ardia\.exe isn't an \.exe under/);
});

test("a live stable feed that carries a nightly stops a publish", (t) => {
  const dirs = world(t);
  writeFileSync(join(dirs.releases, "v0.2.51", "windows-update-stable.feed"), envelope(7000, "0.2.51-nightly.3"));
  refusesLiveFeed(dirs, "windows-update-stable.feed", /stable apps refuse the nightly 0\.2\.51-nightly\.3/);
});

for (const version of ["1", "0.2.1000000000"]) {
  test(`a signed live feed whose version installed apps can't compare (${version}) stops a publish`, (t) => {
    const dirs = world(t);
    writeFileSync(join(dirs.releases, "v0.2.51", "windows-update-nightly.feed"), envelope(9000, version));
    refusesLiveFeed(dirs, "windows-update-nightly.feed", new RegExp(`installed apps can't read ${version.replaceAll(".", "\\.")} as an Ardia version`));
  });
}

test("the live feeds are checked against the pinned release key by default", (t) => {
  const dirs = world(t);
  writeFileSync(join(dirs.releases, "v0.2.51", "windows-update-stable.feed"), envelope(7000, "0.2.51"));
  refusesLiveFeed(dirs, "windows-update-stable.feed", /signature doesn't verify against the release key/, { channel: "stable", build: 7500, pinnedKey: true });
});

const RESTORE = fileURLToPath(new URL("./restore-windows-feeds.sh", import.meta.url));

function restoreFeeds(dirs, { version, build, feedBytes, key = dirs.key, failUpload = "", failAfterUpload = "" }) {
  const feed = join(dirs.dist, "windows", "windows-update.feed");
  writeFileSync(feed, feedBytes ?? envelope(build, version));
  writeFileSync(dirs.log, "");
  const result = spawnSync("bash", [RESTORE, version, feed, "--public-key", key], {
    encoding: "utf8",
    env: { ...process.env, ...ghEnv(dirs), TMPDIR: dirs.temp, LATEST_TAG: "v0.2.51", FAIL_UPLOAD: failUpload, FAIL_AFTER_UPLOAD: failAfterUpload },
  });
  const uploads = readFileSync(dirs.log, "utf8")
    .split("\n")
    .filter(Boolean)
    .map((line) => line.split("\0").filter(Boolean))
    .filter((call) => call[1] === "upload");
  return { ...result, uploads };
}

function live(dirs, name) {
  return readFileSync(join(dirs.releases, "v0.2.51", name));
}

test("a hand-signed stable restores the older stable feed and leaves a newer nightly feed alone", (t) => {
  const dirs = world(t);
  writeFileSync(join(dirs.releases, "v0.2.51", "windows-update-stable.feed"), envelope(7000, "0.2.51"));
  writeFileSync(join(dirs.releases, "v0.2.51", "windows-update-nightly.feed"), envelope(7600, "0.2.52-nightly.1"));
  const { status, stdout, stderr, uploads } = restoreFeeds(dirs, { version: "0.2.52", build: 7500 });
  assert.equal(status, 0, stderr);
  assert.match(stdout, /PASS  windows-update-stable\.feed moves from build 7000 to 7500/);
  assert.match(stdout, /note: the live windows-update-nightly\.feed \(build 7600\) is at or past build 7500, so it stays/);
  assert.deepEqual(uploads.map((call) => call.at(-1).split("/").at(-1)), ["windows-update-stable.feed"]);
  assert.deepEqual(live(dirs, "windows-update-stable.feed"), envelope(7500, "0.2.52"));
  assert.deepEqual(live(dirs, "windows-update-nightly.feed"), envelope(7600, "0.2.52-nightly.1"));
});

test("a feed the release doesn't list counts as build 0 and gets the hand-signed feed", (t) => {
  const dirs = world(t);
  const { status, stderr, stdout } = restoreFeeds(dirs, { version: "0.2.52", build: 7500 });
  assert.equal(status, 0, stderr);
  assert.match(stdout, /PASS  windows-update-stable\.feed moves from build 0 to 7500/);
  assert.match(stdout, /PASS  windows-update-nightly\.feed moves from build 0 to 7500/);
  assert.match(stdout, /PASS  v0\.2\.51 serves the windows-update-stable\.feed just published/);
  assert.deepEqual(live(dirs, "windows-update-stable.feed"), envelope(7500, "0.2.52"));
  assert.deepEqual(live(dirs, "windows-update-nightly.feed"), envelope(7500, "0.2.52"));
});

test("a hand-signed nightly moves only an older nightly feed", (t) => {
  const dirs = world(t);
  writeFileSync(join(dirs.releases, "v0.2.51", "windows-update-stable.feed"), envelope(7000, "0.2.51"));
  writeFileSync(join(dirs.releases, "v0.2.51", "windows-update-nightly.feed"), envelope(7400, "0.2.52-nightly.1"));
  const { status, stderr } = restoreFeeds(dirs, { version: "0.2.52-nightly.2", build: 7500 });
  assert.equal(status, 0, stderr);
  assert.deepEqual(live(dirs, "windows-update-nightly.feed"), envelope(7500, "0.2.52-nightly.2"));
  assert.deepEqual(live(dirs, "windows-update-stable.feed"), envelope(7000, "0.2.51"));
});

test("a listed feed that won't open or download stops the restore before anything uploads", (t) => {
  const dirs = world(t);
  writeFileSync(join(dirs.releases, "v0.2.51", "windows-update-stable.feed"), "not an envelope");
  writeFileSync(join(dirs.releases, "v0.2.51", "windows-update-nightly.feed"), envelope(7400, "0.2.52-nightly.1"));
  const unopened = restoreFeeds(dirs, { version: "0.2.52-nightly.2", build: 7500 });
  assert.notEqual(unopened.status, 0);
  assert.match(unopened.stderr, /v0\.2\.51's windows-update-stable\.feed isn't a Windows update envelope the release key signed/);
  assert.deepEqual(unopened.uploads, []);
  rmSync(join(dirs.releases, "v0.2.51", "windows-update-stable.feed"));
  mkdirSync(join(dirs.releases, "v0.2.51", "windows-update-stable.feed"));
  const undownloaded = restoreFeeds(dirs, { version: "0.2.52", build: 7500 });
  assert.notEqual(undownloaded.status, 0);
  assert.match(undownloaded.stderr, /v0\.2\.51 lists windows-update-stable\.feed but it wouldn't download/);
  assert.deepEqual(undownloaded.uploads, []);
  assert.deepEqual(live(dirs, "windows-update-nightly.feed"), envelope(7400, "0.2.52-nightly.1"));
});

test("a feed signed for another version is refused", (t) => {
  const dirs = world(t);
  const refused = restoreFeeds(dirs, { version: "0.2.53", feedBytes: envelope(7500, "0.2.52") });
  assert.notEqual(refused.status, 0);
  assert.match(refused.stderr, /isn't 0\.2\.53's signed Windows update feed/);
  assert.deepEqual(refused.uploads, []);
});

test("a hand-signed feed the release key didn't sign, or checked with a key that isn't Ed25519, is refused before anything uploads", (t) => {
  const dirs = world(t);
  for (const feedBytes of [envelope(7500, "0.2.52", { key: OTHER_KEY }), Buffer.concat([MAGIC, Buffer.alloc(64, 7), manifest(7500, "0.2.52")])]) {
    const refused = restoreFeeds(dirs, { version: "0.2.52", feedBytes });
    assert.notEqual(refused.status, 0);
    assert.deepEqual(refused.uploads, []);
  }
  const ecKey = join(dirs.temp, "p-256 key.pem");
  writeFileSync(ecKey, generateKeyPairSync("ec", { namedCurve: "P-256" }).publicKey.export({ type: "spki", format: "pem" }));
  const wrongKind = restoreFeeds(dirs, { version: "0.2.52", build: 7500, key: ecKey });
  assert.notEqual(wrongKind.status, 0);
  assert.match(wrongKind.stderr, /the key is not an Ed25519 key/);
  assert.deepEqual(wrongKind.uploads, []);
  assert.throws(() => live(dirs, "windows-update-stable.feed"), /ENOENT/);
});

test("a build that isn't a whole number stops the restore, in the feed or on the release", (t) => {
  const dirs = world(t);
  const unknown = restoreFeeds(dirs, { version: "0.2.52", feedBytes: envelope("unknown", "0.2.52") });
  assert.notEqual(unknown.status, 0);
  assert.deepEqual(unknown.uploads, []);
  writeFileSync(join(dirs.releases, "v0.2.51", "windows-update-nightly.feed"), envelope("invalid", "0.2.52-nightly.1"));
  const invalid = restoreFeeds(dirs, { version: "0.2.52", build: 7500 });
  assert.notEqual(invalid.status, 0);
  assert.match(invalid.stderr, /v0\.2\.51's windows-update-nightly\.feed isn't a Windows update envelope the release key signed/);
  assert.deepEqual(invalid.uploads, []);
});

test("an upload that drops a feed and fails is read back, reported and given its put-it-back command", (t) => {
  const dirs = world(t);
  writeFileSync(join(dirs.releases, "v0.2.51", "windows-update-stable.feed"), envelope(7000, "0.2.51"));
  writeFileSync(join(dirs.releases, "v0.2.51", "windows-update-nightly.feed"), envelope(7400, "0.2.52-nightly.1"));
  const { status, stdout, stderr, uploads } = restoreFeeds(dirs, { version: "0.2.52", build: 7500, failUpload: "windows-update-stable.feed" });
  assert.notEqual(status, 0);
  assert.equal(uploads.length, 2, "each destination uploads by itself");
  assert.match(stdout, /note: gh release upload exited with an error for windows-update-stable\.feed/);
  assert.match(stdout, /FAIL  v0\.2\.51 serves the windows-update-stable\.feed just published \(put it back: /);
  assert.match(stdout, /PASS  v0\.2\.51 serves the windows-update-nightly\.feed just published/);
  assert.match(stderr, /not every feed reads back as uploaded/);
  assert.deepEqual(live(dirs, "windows-update-nightly.feed"), envelope(7500, "0.2.52"));
  const calls = restore(dirs, stdout, "FAIL  v0.2.51 serves the windows-update-stable.feed");
  assert.equal(calls.at(-1)[1], "upload");
  assert.deepEqual(live(dirs, "windows-update-stable.feed"), envelope(7500, "0.2.52"));
});

test("an upload that errors after the release took its bytes is reported as that, not as a failed read-back", (t) => {
  const dirs = world(t);
  writeFileSync(join(dirs.releases, "v0.2.51", "windows-update-nightly.feed"), envelope(7400, "0.2.52-nightly.1"));
  const { status, stdout, stderr } = restoreFeeds(dirs, { version: "0.2.52-nightly.2", build: 7500, failAfterUpload: "windows-update-nightly.feed" });
  assert.equal(status, 0, stderr);
  assert.match(stdout, /note: gh release upload exited with an error for windows-update-nightly\.feed/);
  assert.match(stdout, /PASS  v0\.2\.51 serves the windows-update-nightly\.feed just published/);
  assert.match(stdout, /note: gh release upload exited with an error, but v0\.2\.51 serves every feed just uploaded, byte for byte/);
  assert.doesNotMatch(stdout + stderr, /put it back|reads back as uploaded/);
  assert.deepEqual(live(dirs, "windows-update-nightly.feed"), envelope(7500, "0.2.52-nightly.2"));
});
