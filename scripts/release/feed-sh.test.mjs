import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmodSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../..", import.meta.url));
const feedSh = join(root, "scripts/release/feed.sh");
const onMac = { skip: process.platform !== "darwin" && "feed.sh reads the app's Info.plist with PlistBuddy, on macOS" };
const upstream = "https://github.com/ardia-browser/ardia/releases/latest/download/appcast-x86_64.xml";
const appcast = (version) =>
  `<?xml version="1.0"?><rss xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle"><channel><item><sparkle:shortVersionString>${version}</sparkle:shortVersionString></item></channel></rss>`;

const curl = `#!/usr/bin/env bash
url="\${@: -1}"
for arg in "$@"; do
  case "$arg" in
    "%{http_code} %{redirect_url}") printf '%s' "$STUB_REDIRECT"; exit 0 ;;
    "%{http_code}") printf '%s' "$STUB_UPSTREAM"; exit 0 ;;
  esac
done
[ -n "$STUB_FEED" ] || { echo "curl: (22) The requested URL returned error: 404" >&2; exit 22; }
printf '%s' "$STUB_FEED"
`;

const gh = `#!/usr/bin/env bash
echo "gh $*" >> "$STUB_GH_LOG"
[ "$1 $2 $3" = "api --paginate repos/ardia-browser/ardia/releases?per_page=100" ] || { echo "unexpected: gh $*" >&2; exit 2; }
[ "\${STUB_GH_FAIL:-}" != 1 ] || exit 1
printf '%s' "$STUB_CARRIED"
`;

function check(t, { arch, feedUrl, env, before = true }) {
  const work = mkdtempSync(join(tmpdir(), "ac-feed-sh-"));
  t.after(() => rmSync(work, { recursive: true, force: true }));
  const version = "0.2.52-nightly.1";
  const suffix = arch === "x86_64" ? "-x86_64" : "";
  const contents = join(work, "dist", `${version}${suffix}`, "export/Ardia.app/Contents");
  mkdirSync(contents, { recursive: true });
  writeFileSync(join(contents, "Info.plist"), `<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>SUFeedURL</key><string>${feedUrl}</string></dict></plist>`);
  mkdirSync(join(work, "bin"));
  writeFileSync(join(work, "bin/curl"), curl);
  writeFileSync(join(work, "bin/gh"), gh);
  chmodSync(join(work, "bin/curl"), 0o755);
  chmodSync(join(work, "bin/gh"), 0o755);
  const app = join(contents, "..");
  const args = [version, ...(before ? ["--before-publish"] : []), app];
  return spawnSync(feedSh, args, {
    encoding: "utf8",
    env: { ...process.env, PATH: `${join(work, "bin")}:${process.env.PATH}`, ARDIA_ARCH: arch, STUB_FEED: "", STUB_REDIRECT: "", STUB_UPSTREAM: "", STUB_CARRIED: "", STUB_GH_LOG: join(work, "gh.log"), ...env },
  });
}

test("feed.sh resolves the Intel app in dist/<version>-x86_64", onMac, (t) => {
  const version = `0.0.1-nightly.${process.pid}`;
  const intel = join(root, "dist", `${version}-x86_64`);
  t.after(() => rmSync(intel, { recursive: true, force: true }));
  mkdirSync(join(intel, "export/Ardia.app/Contents"), { recursive: true });
  writeFileSync(join(intel, "export/Ardia.app/Contents/Info.plist"), `<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>SUFeedURL</key><string>https://ardia.dev/appcast-x86_64.xml</string></dict></plist>`);
  const bin = mkdtempSync(join(tmpdir(), "ac-feed-sh-bin-"));
  t.after(() => rmSync(bin, { recursive: true, force: true }));
  writeFileSync(join(bin, "curl"), curl);
  chmodSync(join(bin, "curl"), 0o755);
  const result = spawnSync(feedSh, [version], { encoding: "utf8", env: { ...process.env, PATH: `${bin}:${process.env.PATH}`, ARDIA_ARCH: "x86_64", STUB_FEED: appcast(version) } });
  assert.equal(result.status, 0, result.stdout + result.stderr);
  assert.match(result.stdout, /^PASS {2}feed lists \S+ {2}\(https:\/\/ardia\.dev\/appcast-x86_64\.xml\)/);
});

test("before the first Intel publish, a 404 behind ardia.dev's redirect to GitHub passes when no release ever published the Intel feed", onMac, (t) => {
  const result = check(t, { arch: "x86_64", feedUrl: "https://ardia.dev/appcast-x86_64.xml", env: { STUB_REDIRECT: `302 ${upstream}`, STUB_UPSTREAM: "404" } });
  assert.equal(result.status, 0, result.stdout + result.stderr);
  assert.match(result.stdout, /^PASS {2}feed redirects to \S+appcast-x86_64\.xml, and no release has published appcast-x86_64\.xml yet: the first x86_64 publish starts it/);
});

test("a 404 for an Intel feed some release already published, or a history that can't be read, fails loudly", onMac, (t) => {
  const lost = check(t, { arch: "x86_64", feedUrl: "https://ardia.dev/appcast-x86_64.xml", env: { STUB_REDIRECT: `302 ${upstream}`, STUB_UPSTREAM: "404", STUB_CARRIED: "v0.2.51\nv0.2.51-nightly.3\n" } });
  assert.notEqual(lost.status, 0);
  assert.match(lost.stdout, /^FAIL {2}feed answers {2}\(\S+ is a 404, but v0\.2\.51 already published appcast-x86_64\.xml: the x86_64 feed is lost from the latest release/);

  const unread = check(t, { arch: "x86_64", feedUrl: "https://ardia.dev/appcast-x86_64.xml", env: { STUB_REDIRECT: `302 ${upstream}`, STUB_UPSTREAM: "404", STUB_GH_FAIL: "1" } });
  assert.notEqual(unread.status, 0);
  assert.match(unread.stdout, /the release history couldn't be read/);
});

test("a missing Intel feed fails when ardia.dev doesn't redirect to GitHub, after a publish, and for Apple Silicon", onMac, (t) => {
  const unredirected = check(t, { arch: "x86_64", feedUrl: "https://ardia.dev/appcast-x86_64.xml", env: { STUB_REDIRECT: "404 ", STUB_UPSTREAM: "404" } });
  assert.notEqual(unredirected.status, 0);
  assert.match(unredirected.stdout, /^FAIL {2}feed redirects to \S+ {2}\(https:\/\/ardia\.dev\/appcast-x86_64\.xml answers '404'\)/);

  const broken = check(t, { arch: "x86_64", feedUrl: "https://ardia.dev/appcast-x86_64.xml", env: { STUB_REDIRECT: `302 ${upstream}`, STUB_UPSTREAM: "500" } });
  assert.notEqual(broken.status, 0);
  assert.match(broken.stdout, /answers 500, not an appcast or the first release's 404/);

  const after = check(t, { arch: "x86_64", feedUrl: "https://ardia.dev/appcast-x86_64.xml", before: false, env: { STUB_REDIRECT: `302 ${upstream}`, STUB_UPSTREAM: "404" } });
  assert.notEqual(after.status, 0);
  assert.match(after.stdout, /^FAIL {2}feed answers/);

  const arm = check(t, { arch: "arm64", feedUrl: "https://ardia.dev/appcast.xml", env: { STUB_REDIRECT: "302 https://github.com/ardia-browser/ardia/releases/latest/download/appcast.xml", STUB_UPSTREAM: "404" } });
  assert.notEqual(arm.status, 0);
  assert.match(arm.stdout, /^FAIL {2}feed answers/);
});

test("a published feed passes as before, for either architecture", onMac, (t) => {
  for (const [arch, feedUrl] of [["arm64", "https://ardia.dev/appcast.xml"], ["x86_64", "https://ardia.dev/appcast-x86_64.xml"]]) {
    const result = check(t, { arch, feedUrl, before: false, env: { STUB_FEED: appcast("0.2.52-nightly.1") } });
    assert.equal(result.status, 0, result.stdout + result.stderr);
    assert.match(result.stdout, new RegExp(`^PASS {2}feed lists 0\\.2\\.52-nightly\\.1 {2}\\(${feedUrl.replaceAll(".", "\\.")}\\)`));
  }
});
