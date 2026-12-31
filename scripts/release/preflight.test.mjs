import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { generateKeyPairSync, sign } from "node:crypto";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { channelOf, feedFacts, parsedItems, preflight, versionSettings } from "./preflight.mjs";
import { requirePackage } from "../lib/packages.cjs";
import "../lib/scratch-git.mjs";
import { testFolder } from "../lib/test-folder.mjs";

const YAML = requirePackage("yaml");

const root = fileURLToPath(new URL("../..", import.meta.url));
const tool = join(root, "scripts/release/preflight.mjs");
const VERSION_FILE = "version.env";
const PLIST = "crates/app/resources/Info.plist";
const HISTORY = "spec/data/official-plugins-history.json";
const MAC_SHA = "a".repeat(64);
const LINUX_SHA = "b".repeat(64);

function pluginFixture(dir, version) {
  const plugin = (name, version, sha256) => ({
    name, version, title: name, blurb: "Test plugin", icon: "terminal",
    release: `https://github.com/ardia-browser/plugins/releases/download/${name}-v${version}`,
    artifacts: {
      "macos-arm64": { file: "mac.tar.gz", sha256 },
      "linux-x64": { file: "linux.tar.gz", sha256: LINUX_SHA },
    },
  });
  const plugins = [plugin("cli", "0.1.0", "c".repeat(64)), plugin("other", "0.3.0", MAC_SHA)];
  const entries = Object.fromEntries(plugins.map(({ name, version: pinned, artifacts }) => [
    name, [{ release: `v${version}`, version: pinned, artifact: artifacts["macos-arm64"].sha256 }],
  ]));
  mkdirSync(dirname(join(dir, HISTORY)), { recursive: true });
  writeFileSync(join(dir, "spec/data/official-plugins.json"), JSON.stringify({ version: 1, plugins }));
  writeFileSync(join(dir, HISTORY), JSON.stringify({ version: 1, plugins: entries }));
}

function feed(items) {
  const body = items
    .map(([version, build, channel]) => `        <item>
            <title>${version}</title>
            <sparkle:version>${build}</sparkle:version>
            <sparkle:shortVersionString>${version}</sparkle:shortVersionString>
${channel ? `            <sparkle:channel>${channel}</sparkle:channel>\n` : ""}        </item>
`)
    .join("");
  return `<?xml version="1.0" standalone="yes"?>
<rss xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle" version="2.0">
    <channel>
        <title>Ardia</title>
${body}    </channel>
</rss>
`;
}

const LIVE = feed([
  ["1.2.3-nightly.2", 41, "nightly"],
  ["1.2.2", 40],
  ["1.2.3-nightly.1", 39, "nightly"],
]);

function fixture({ version = "1.2.3", builds = [42], versions, minMacos = "15.0", notes = "---\ndate: 2026-11-22\nheadline: A test release.\n---\n\n- A fix.\n", plistVersion = "@VERSION@", plistBuild = "@BUILD@" } = {}) {
  const dir = testFolder("ac-preflight-");
  pluginFixture(dir, version);
  const marketing = versions ?? [version];
  writeFileSync(
    join(dir, VERSION_FILE),
    [...marketing.map((value) => `ARDIA_VERSION=${value}`), ...builds.map((build) => `ARDIA_BUILD=${build}`), `ARDIA_MIN_MACOS=${minMacos}`, ""].join("\n"),
  );
  mkdirSync(dirname(join(dir, PLIST)), { recursive: true });
  writeFileSync(
    join(dir, PLIST),
    `<plist version="1.0">\n<dict>\n\t<key>CFBundleShortVersionString</key>\n\t<string>${plistVersion}</string>\n\t<key>CFBundleVersion</key>\n\t<string>${plistBuild}</string>\n</dict>\n</plist>\n`,
  );
  mkdirSync(join(dir, "apps/site/src/content/release-notes"), { recursive: true });
  if (notes !== null) writeFileSync(join(dir, `apps/site/src/content/release-notes/${version}.md`), notes);
  return dir;
}

function stubFetch(responses) {
  const calls = [];
  const impl = async (url) => {
    calls.push(url);
    const next = responses.length > 1 ? responses.shift() : responses[0];
    if (next instanceof Error) throw next;
    return { ok: next.status === 200, status: next.status, arrayBuffer: async () => Buffer.from(next.body ?? "") };
  };
  return { impl, calls };
}

const FEED_URL = "https://example.invalid/appcast.xml";

async function run(options) {
  const fetch = stubFetch(options.responses ?? [{ status: 200, body: LIVE }]);
  const result = await preflight({ feed: FEED_URL, windowsFeeds: "none", fetchImpl: fetch.impl, retryDelayMs: 0, ...options });
  const by = (level) => result.results.filter((r) => r.level === level).map((r) => r.message);
  return { ...result, fails: by("fail"), warns: by("warn"), notes: by("note"), passes: by("pass"), calls: fetch.calls };
}

function withoutReleaseInputs(env) {
  const copy = { ...env };
  for (const name of ["GPUI_REF", "PORT_SHA"]) delete copy[name];
  return copy;
}

test("channelOf takes stable and nightly versions only", () => {
  assert.equal(channelOf("0.2.48"), "stable");
  assert.equal(channelOf("0.2.49-nightly.3"), "nightly");
  for (const bad of ["0.2", "v0.2.48", "0.2.48-beta.1", "0.2.48-nightly", "0.2.48 "]) assert.equal(channelOf(bad), null, bad);
});

test("versionSettings counts every line that sets a key", () => {
  const text = "ARDIA_VERSION=1.0\nARDIA_VERSION=1.0 \nARDIA_VERSION=1.1\nOTHER_ARDIA_VERSION=2.0\n";
  assert.deepEqual(versionSettings(text, "ARDIA_VERSION"), { count: 3, distinct: ["1.0", "1.1"] });
});

test("feedFacts reads the newest build of either channel and whether the version is listed", () => {
  assert.deepEqual(feedFacts(LIVE, "1.2.2"), { newest: 41, newestOther: 41, listed: true, listedBuilds: [40], latestStable: null, items: 3 });
  assert.deepEqual(feedFacts(LIVE, "1.2.3-nightly.2"), { newest: 41, newestOther: 40, listed: true, listedBuilds: [41], latestStable: "1.2.2", items: 3 });
  assert.deepEqual(feedFacts(LIVE, "1.2.3"), { newest: 41, newestOther: 41, listed: false, listedBuilds: [], latestStable: "1.2.2", items: 3 });
  assert.equal(feedFacts("<html>not found</html>", "1.2.3"), null);
});

test("a clean release passes with one fetch of the feed, and the feed is handed on", async () => {
  const root = fixture();
  const feedOut = join(root, "base.xml");
  const result = await run({ version: "1.2.3", root, feedOut });
  assert.deepEqual(result.fails, []);
  assert.equal(result.ok, true);
  assert.equal(result.releaseBuild, 42);
  assert.deepEqual(result.calls, [FEED_URL]);
  assert.equal(readFileSync(feedOut, "utf8"), LIVE);
});

for (const mode of ["dry-run", "release"]) {
  const version = "1.2.3-nightly.3";
  test(`${mode} accepts matching plugin history without a Git checkout`, async () => {
    const result = await run({ version, mode, root: fixture({ version }), feed: "none" });
    assert.deepEqual(result.fails, []);
    assert.equal(result.ok, true);
  });

  for (const [problem, change] of [
    ["missing tag", { release: "v1.2.3-nightly.2" }],
    ["wrong version", { version: "0.2.0" }],
    ["wrong SHA-256", { artifact: LINUX_SHA }],
  ]) {
    test(`${mode} rejects plugin history with a ${problem} for the second plugin`, async () => {
      const root = fixture({ version });
      const path = join(root, HISTORY);
      const history = JSON.parse(readFileSync(path, "utf8"));
      Object.assign(history.plugins.other[0], change);
      writeFileSync(path, JSON.stringify(history));
      const result = await run({ version, mode, root, feed: "none" });
      assert.equal(result.ok, false);
      assert.equal(result.fails.length, 1);
      for (const expected of [HISTORY, "other", `v${version}`, "0.3.0", MAC_SHA]) {
        assert.ok(result.fails[0].includes(expected), result.fails[0]);
      }
    });
  }
}

test("a build number at or below the feed's newest fails in every mode, a nightly's build included", async () => {
  for (const mode of ["release", "dry-run", "candidate"]) {
    const result = await run({ version: "1.2.3", root: fixture({ builds: [41] }), mode });
    assert.equal(result.ok, false, mode);
    assert.match(result.fails.join("\n"), /build number \(41\) must be above every build in the feed, nightly or stable \(newest: 41\)/);
  }
});

const WINDOWS_KEY = generateKeyPairSync("ed25519");

function windowsFeed(version, build) {
  const x64 = { url: `https://github.com/ardia-browser/ardia/releases/download/v${version}/Ardia-${version}-windows-x64-setup.exe`, sha256: "c".repeat(64), bytes: 9 };
  const manifest = Buffer.from(JSON.stringify({ version, build, x64 }));
  return Buffer.concat([Buffer.from("ardia-windows-update 1\n"), sign(null, manifest, WINDOWS_KEY.privateKey), manifest]);
}

async function runWithWindows({ version = "1.2.3-nightly.3", build, mode = "release", stable, nightly, appcast = LIVE }) {
  const calls = [];
  const answers = { "appcast.xml": appcast, "windows-update-stable.feed": stable, "windows-update-nightly.feed": nightly };
  const fetchImpl = async (url) => {
    calls.push(url);
    const answer = answers[url.split("/").at(-1)];
    return typeof answer === "number" ? new Response("", { status: answer }) : new Response(answer);
  };
  const windowsKey = WINDOWS_KEY.publicKey.export({ type: "spki", format: "pem" });
  const { ok, results } = await preflight({ version, mode, root: fixture({ version, builds: [build] }), feed: FEED_URL, windowsKey, fetchImpl, retryDelayMs: 0 });
  const said = (level) => results.filter((result) => result.level === level).map(({ message }) => message).join("\n");
  return { ok, calls, fails: said("fail"), notes: said("note") };
}

test("a build that isn't above a live Windows feed fails in every mode, though it is above the whole appcast (#20274)", async () => {
  const shipped = windowsFeed("1.2.2", 12919);
  for (const mode of ["release", "dry-run", "candidate"]) {
    const stuck = await runWithWindows({ build: 178, mode, stable: shipped, nightly: shipped });
    assert.equal(stuck.ok, false, mode);
    for (const name of ["stable", "nightly"]) assert.match(stuck.fails, new RegExp(`must be above the live Windows ${name} feed \\(1\\.2\\.2, build 12919\\), or installed Windows apps never update`), mode);
  }
  const equal = await runWithWindows({ build: 12919, stable: shipped, nightly: shipped });
  assert.equal(equal.ok, false, "another version under the same build is never offered");
  const higher = await runWithWindows({ build: 15001, stable: shipped, nightly: shipped });
  assert.equal(higher.fails, "");
  assert.deepEqual(higher.calls.slice(1).sort(), ["nightly", "stable"].map((name) => `https://github.com/ardia-browser/ardia/releases/latest/download/windows-update-${name}.feed`));
});

test("the live Windows feed may already be this release, and a missing one holds nothing back", async () => {
  const again = await runWithWindows({ version: "1.2.3-nightly.2", build: 41, mode: "dry-run", stable: 404, nightly: windowsFeed("1.2.3-nightly.2", 41) });
  assert.equal(again.fails, "");
  assert.match(again.notes, /nightly feed \(1\.2\.3-nightly\.2, build 41\) is this release already/);
  assert.match(again.notes, /no live Windows stable feed/);
});

test("a live Windows feed that can't be read or trusted stops a release and a dry run, while a candidate goes on", async () => {
  const good = windowsFeed("1.2.2", 40);
  const tampered = Buffer.from(good.toString("latin1").replace('"build":40', '"build":10'), "latin1");
  for (const [nightly, why] of [[tampered, /signature doesn't verify/], [503, /answered HTTP 503/], ["<html>", /isn't a Windows update envelope/]]) {
    for (const mode of ["release", "dry-run"]) {
      const { ok, fails } = await runWithWindows({ build: 42, mode, stable: good, nightly });
      assert.equal(ok, false, mode);
      assert.match(fails, why);
    }
    assert.equal((await runWithWindows({ build: 42, mode: "candidate", stable: good, nightly })).ok, true);
  }
});

test("a version file that sets the version or the build twice fails, even in a dry run", async () => {
  const builds = await run({ version: "1.2.3", root: fixture({ builds: [42, 43] }), mode: "dry-run" });
  assert.match(builds.fails.join("\n"), /sets ARDIA_BUILD 2 times: 42, 43/);
  const versions = await run({ version: "1.2.3", root: fixture({ versions: ["1.2.3", "1.2.2"] }), mode: "dry-run" });
  assert.match(versions.fails.join("\n"), /sets ARDIA_VERSION 2 times: 1.2.3, 1.2.2/);
  const unnumbered = await run({ version: "1.2.3", root: fixture({ builds: ["42a"] }), mode: "dry-run" });
  assert.match(unnumbered.fails.join("\n"), /ARDIA_BUILD is 42a, not a whole number/);
  const minimum = await run({ version: "1.2.3", root: fixture({ minMacos: "15.4" }), mode: "dry-run" });
  assert.match(minimum.fails.join("\n"), /ARDIA_MIN_MACOS isn't one whole macOS version: 15.4/);
});

test("ARDIA_VERSION must be the version, except for a local candidate, which takes the next build", async () => {
  const root = fixture({ version: "1.2.2", notes: null });
  for (const mode of ["release", "dry-run"]) {
    const result = await run({ version: "1.2.3", root, mode });
    assert.match(result.fails.join("\n"), /ARDIA_VERSION is 1.2.2: commit the bump to 1.2.3/, mode);
    assert.match(result.fails.join("\n"), /no apps\/site\/src\/content\/release-notes\/1\.2\.3\.md/, mode);
  }
  const candidate = await run({ version: "1.2.3", root, mode: "candidate" });
  assert.deepEqual(candidate.fails, []);
  assert.equal(candidate.releaseBuild, 43);
});

test("notes that are empty, bodiless or unreadable fail", async () => {
  const empty = await run({ version: "1.2.3", root: fixture({ notes: "" }), mode: "dry-run" });
  assert.match(empty.fails.join("\n"), /1.2.3.md is empty/);
  const bodiless = await run({ version: "1.2.3", root: fixture({ notes: "---\ndate: 2026-11-22\nheadline: Hi.\n---\n\n" }), mode: "dry-run" });
  assert.match(bodiless.fails.join("\n"), /has frontmatter but no notes under it/);
  const broken = await run({ version: "1.2.3", root: fixture({ notes: "---\nheadline: Hi.\n---\n\n- x\n" }), mode: "candidate" });
  assert.match(broken.fails.join("\n"), /needs date: YYYY-MM-DD/);
});

test("an Info.plist with a hard-coded version fails", async () => {
  const result = await run({ version: "1.2.3", root: fixture({ plistVersion: "1.2.3", plistBuild: "42" }), mode: "dry-run" });
  assert.match(result.fails.join("\n"), /CFBundleShortVersionString 1.2.3, not @VERSION@/);
  assert.match(result.fails.join("\n"), /CFBundleVersion 42, not @BUILD@/);
});

test("an already released nightly that is still the newest build only warns in a dry run, and stops a real release", async () => {
  const root = fixture({ version: "1.2.3-nightly.2", builds: [41] });
  const dry = await run({ version: "1.2.3-nightly.2", root, mode: "dry-run" });
  assert.deepEqual(dry.fails, []);
  assert.match(dry.warns.join("\n"), /the feed already lists 1.2.3-nightly.2 \(a real release would stop here\)/);
  const real = await run({ version: "1.2.3-nightly.2", root, mode: "release" });
  assert.match(real.fails.join("\n"), /the feed already lists 1.2.3-nightly.2/);
});

test("an already released stable, or one with a newer build above it, fails a dry run, which publish.sh would refuse at its end", async () => {
  const root = fixture({ version: "1.2.2", builds: [40] });
  const dry = await run({ version: "1.2.2", root, mode: "dry-run" });
  assert.match(dry.fails.join("\n"), /build number \(40\) must be above every build in the feed, nightly or stable \(newest: 41\)/);
  assert.match(dry.fails.join("\n"), /already lists 1.2.2: publish.sh --dry-run refuses a stable/);
  const candidate = await run({ version: "1.2.2", root, mode: "candidate" });
  assert.match(candidate.fails.join("\n"), /build number \(40\)/);
  const newest = feed([["1.2.2", 40]]);
  const alone = await run({ version: "1.2.2", root, mode: "candidate", responses: [{ status: 200, body: newest }] });
  assert.deepEqual(alone.fails, []);
  assert.match(alone.warns.join("\n"), /already lists 1.2.2/);
});

test("an empty feed fails unless it's --feed none or a 404 with --allow-no-feed", async () => {
  const root = fixture();
  const empty = join(root, "empty.xml");
  writeFileSync(empty, "");
  for (const mode of ["release", "dry-run"]) {
    const file = await run({ version: "1.2.3", root, mode, feed: empty });
    assert.match(file.fails.join("\n"), /empty\.xml is empty: only --feed none/, mode);
    const body = await run({ version: "1.2.3", root, mode, allowNoFeed: true, responses: [{ status: 200, body: "" }] });
    assert.match(body.fails.join("\n"), /appcast\.xml is empty/, mode);
  }
});

test("--values-out hands release.sh the values it checked, the .0 taken off", async () => {
  const root = fixture();
  const valuesOut = join(root, "values");
  const result = await run({ version: "1.2.3", root, valuesOut });
  assert.deepEqual(result.fails, []);
  assert.equal(readFileSync(valuesOut, "utf8"), "project_version=1.2.3\nproject_build=42\nrelease_build=42\nmin_macos=15\nalready_released=none\n");
  const candidate = await run({ version: "1.2.4", root: fixture({ notes: null }), mode: "candidate", valuesOut });
  assert.deepEqual(candidate.fails, []);
  assert.equal(readFileSync(valuesOut, "utf8"), "project_version=1.2.3\nproject_build=42\nrelease_build=43\nmin_macos=15\nalready_released=none\n");
});

test("an unreadable feed stops a release and a dry run, while a candidate starts from nothing", async () => {
  const root = fixture();
  for (const mode of ["release", "dry-run"]) {
    const down = await run({ version: "1.2.3", root, mode, responses: [new Error("socket hang up")] });
    assert.match(down.fails.join("\n"), /couldn't fetch .*socket hang up/, mode);
    assert.equal(down.calls.length, 3, "retries transient feed errors");
    const html = await run({ version: "1.2.3", root, mode, responses: [{ status: 200, body: "<html></html>" }] });
    assert.match(html.fails.join("\n"), /isn't a whole Sparkle appcast/);
    const missing = await run({ version: "1.2.3", root, mode, responses: [{ status: 404 }] });
    assert.match(missing.fails.join("\n"), /answered HTTP 404/);
    assert.equal(missing.calls.length, 1, "does not retry 404");
  }
  const feedOut = join(root, "base.xml");
  const candidate = await run({ version: "1.2.3", root, mode: "candidate", feedOut, responses: [{ status: 500 }] });
  assert.deepEqual(candidate.fails, []);
  assert.equal(readFileSync(feedOut, "utf8"), "");
});

test("transient feed timeouts and 5xx responses retry before failing", async () => {
  const root = fixture();
  const afterTimeout = await run({
    version: "1.2.3",
    root,
    responses: [new Error("The operation was aborted due to timeout"), { status: 200, body: LIVE }],
  });
  assert.deepEqual(afterTimeout.fails, []);
  assert.equal(afterTimeout.ok, true);
  assert.equal(afterTimeout.calls.length, 2);
  const after503 = await run({
    version: "1.2.3",
    root,
    responses: [{ status: 503 }, { status: 502 }, { status: 200, body: LIVE }],
  });
  assert.deepEqual(after503.fails, []);
  assert.equal(after503.ok, true);
  assert.equal(after503.calls.length, 3);
  const forbidden = await run({ version: "1.2.3", root, responses: [{ status: 403 }] });
  assert.equal(forbidden.ok, false);
  assert.equal(forbidden.calls.length, 1);
});

test("--allow-no-feed takes a 404 as the first release's missing feed, and --feed none or a file needs no network", async () => {
  const root = fixture();
  const first = await run({ version: "1.2.3", root, allowNoFeed: true, responses: [{ status: 404 }] });
  assert.deepEqual(first.fails, []);
  const none = await run({ version: "1.2.3", root, feed: "none" });
  assert.deepEqual(none.fails, []);
  assert.deepEqual(none.calls, []);
  const file = join(root, "feed.xml");
  writeFileSync(file, LIVE);
  const local = await run({ version: "1.2.3", root, feed: file });
  assert.deepEqual(local.fails, []);
  assert.deepEqual(local.calls, []);
});

test("the CLI refuses a bad version and finishes the repo's own checks without reaching the network", () => {
  const bad = spawnSync(process.execPath, [tool, "1.2", "--feed", "none", "--github"], { encoding: "utf8" });
  assert.equal(bad.status, 1);
  assert.match(bad.stdout, /::error::1.2 is neither/);
  const usage = spawnSync(process.execPath, [tool, "1.2.3", "--mode", "yolo"], { encoding: "utf8" });
  assert.equal(usage.status, 64);
  const version = versionSettings(readFileSync(join(root, VERSION_FILE), "utf8"), "ARDIA_VERSION").distinct[0];
  const own = spawnSync(process.execPath, [tool, version, "--mode", "candidate", "--feed", "none"], { encoding: "utf8", timeout: 120_000 });
  assert.ifError(own.error);
  assert.equal(own.status, 0, own.stdout + own.stderr);
});

test("a feed cut off, not well-formed, without items, or with items appcast.py would read differently is refused before it reaches Sparkle", async () => {
  const root = fixture();
  const cut = LIVE.slice(0, LIVE.indexOf("</item>"));
  const unclosed = LIVE.replace("</channel>", "        <item>\n            <title>half</title>\n    </channel>");
  const buildless = LIVE.replace("<sparkle:version>40</sparkle:version>", "");
  const itemless = feed([]);
  const attributed = LIVE.replace("<item>", '<item id="x">').replace("</item>", "</item >");
  const mismatched = LIVE.replace("<sparkle:shortVersionString>1.2.2</sparkle:shortVersionString>", "<sparkle:shortVersionString>1.2.2</sparkle:version>");
  const langChannel = LIVE.replace("<channel>", '<channel xml:lang="en">');
  const wrapped = LIVE.replace("        <item>", "        <group><item>").replace("</item>\n", "</item></group>\n");
  const entities = LIVE.replace("<rss", '<!DOCTYPE rss [<!ENTITY a "aaaaaaaaaa">]>\n<rss').replace("<title>Ardia</title>", "<title>&a;</title>");
  const huge = LIVE.replace("<title>Ardia</title>", `<title>${"x".repeat(9 * 1024 * 1024)}</title>`);
  const cases = { cut, unclosed, buildless, itemless, attributed, mismatched, langChannel, wrapped, entities, huge };
  for (const [name, body] of Object.entries(cases)) {
    const feedOut = join(root, "base.xml");
    const result = await run({ version: "1.2.3", root, feedOut, mode: "dry-run", responses: [{ status: 200, body }] });
    assert.match(result.fails.join("\n"), name === "huge" ? /is over 8388608 bytes/ : /isn't a whole Sparkle appcast/, name);
    assert.equal(readFileSync(feedOut, "utf8"), "", name);
  }
  assert.equal(feedFacts(huge, "1.2.3"), null, "feedFacts refuses an oversized feed passed as a file too");
});

test("a dry run of a listed nightly whose build differs from the checkout's fails, as publish.sh would", async () => {
  const live = feed([["1.2.4-nightly.1", 140, "nightly"], ["1.2.3", 138]]);
  const result = await run({ version: "1.2.4-nightly.1", root: fixture({ version: "1.2.4-nightly.1", builds: [139] }), mode: "dry-run", responses: [{ status: 200, body: live }] });
  assert.match(result.fails.join("\n"), /already lists 1.2.4-nightly.1 as build 140, not 139/);
});

test("a stable that isn't above the latest stable in the feed fails, as publish.sh would refuse it", async () => {
  const root = fixture({ version: "1.2.1", builds: [42] });
  for (const mode of ["release", "dry-run"]) {
    const result = await run({ version: "1.2.1", root, mode });
    assert.match(result.fails.join("\n"), /1.2.1 isn't above the latest stable release in the feed \(1.2.2\)/, mode);
  }
  const candidate = await run({ version: "1.2.1", root, mode: "candidate" });
  assert.deepEqual(candidate.fails, []);
  assert.match(candidate.warns.join("\n"), /isn't above the latest stable/);
  const nightly = await run({ version: "1.2.1-nightly.1", root: fixture({ version: "1.2.1-nightly.1", builds: [42] }) });
  assert.deepEqual(nightly.fails, []);
});

test("an answer whose body isn't read is let go, so an open connection can't keep preflight waiting (#19086)", async () => {
  const root = fixture();
  for (const [status, headers, options, attempts] of [[404, {}, { allowNoFeed: true }, 1], [404, {}, {}, 1], [500, {}, { fetchAttempts: 3 }, 3], [200, { "content-length": "9000000" }, {}, 1]]) {
    let asked = 0;
    let letGo = 0;
    const fetchImpl = async () => {
      asked++;
      return new Response(new ReadableStream({ cancel: () => void letGo++ }), { status, headers });
    };
    await preflight({ version: "1.2.3", root, feed: FEED_URL, windowsFeeds: "none", fetchImpl, retryDelayMs: 0, ...options });
    assert.deepEqual([asked, letGo], [attempts, attempts], `${status} ${JSON.stringify(headers)}`);
  }
});

test("the 8 MB cap counts UTF-8 bytes while the body streams, and applies to a feed file too", async () => {
  const root = fixture();
  const body = LIVE.replace("<title>Ardia</title>", `<title>${"é".repeat(4_500_000)}</title>`);
  const result = await preflight({ version: "1.2.3", root, feed: FEED_URL, windowsFeeds: "none", fetchImpl: async () => new Response(body, { status: 200 }) });
  assert.match(result.results.filter((r) => r.level === "fail").map((r) => r.message).join("\n"), /is over 8388608 bytes/);
  const file = join(root, "big.xml");
  writeFileSync(file, body);
  const local = await run({ version: "1.2.3", root, feed: file });
  assert.match(local.fails.join("\n"), /big\.xml is over 8388608 bytes/);
});

test("already_released says nightly-newest only when a dry run let a released nightly at this build through", async () => {
  const root = fixture({ version: "1.2.3-nightly.2", builds: [41] });
  const valuesOut = join(root, "values");
  await run({ version: "1.2.3-nightly.2", root, mode: "dry-run", valuesOut });
  assert.match(readFileSync(valuesOut, "utf8"), /^already_released=nightly-newest$/m);
  const missing = fixture({ version: "1.2.4", builds: [42] });
  await run({ version: "1.2.4", root: missing, mode: "dry-run", valuesOut, allowNoFeed: true, responses: [{ status: 404 }] });
  assert.match(readFileSync(valuesOut, "utf8"), /^already_released=none$/m);
});

function preflightStep() {
  const workflow = YAML.parse(readFileSync(join(root, ".github/workflows/release.yml"), "utf8"));
  const step = workflow.jobs["generalized-tests"].steps.find((candidate) => candidate.id === "plan");
  assert.ok(step?.run, "release.yml preflight has a plan step");
  return step.run;
}

test("release metadata and CI are checked on the picked release commit", () => {
  const dir = testFolder("ac-preflight-step-");
  mkdirSync(join(dir, "scripts/release"), { recursive: true });
  writeFileSync(join(dir, "node"), '#!/bin/bash\necho "$*"\nexit "$CHECK_RESULT"\n', { mode: 0o755 });
  writeFileSync(join(dir, "gh"), '#!/bin/bash\n[[ "$2" == *"head_sha=picked&"* ]] || exit 1\nprintf "1\\tcompleted\\tsuccess\\n"\n', { mode: 0o755 });
  for (const dry of [true, false]) {
    for (const code of [0, 1]) {
      const result = spawnSync("bash", ["-c", preflightStep()], {
        cwd: dir, encoding: "utf8",
        env: { ...withoutReleaseInputs(process.env), PATH: `${dir}:${process.env.PATH}`, VERSION: "1.2.3", DRY_RUN: String(dry), SOURCE_SHA: "picked", GITHUB_SHA: "head", GITHUB_REPOSITORY: "example/test", GITHUB_OUTPUT: "out", CHECK_RESULT: String(code) },
      });
      assert.equal(result.status, code, result.stderr);
      assert.equal(result.stdout, `scripts/release/preflight.mjs 1.2.3 --github --mode ${dry ? "dry-run" : "release"}\n`);
    }
  }
});

test("a feed that isn't well-formed is refused before the item scan, so thousands of unclosed items cost nothing", async () => {
  const body = LIVE.replace("</channel>", `${"<item>".repeat(200_000)}</channel>`);
  const parses = [];
  assert.equal(feedFacts(body, "1.2.3", { parse: (xml) => (parses.push(parsedItems(xml)), parses.at(-1)) }), null);
  assert.deepEqual(parses, [null], "the parser refused the feed, so the item scan never ran");
});

test("a feed that doesn't parse fails the preflight as not a whole appcast, before any item scan", async () => {
  const body = LIVE.replace("</channel>", `${"<item>".repeat(200_000)}</channel>`);
  const result = await run({ version: "1.2.3", root: fixture(), mode: "dry-run", responses: [{ status: 200, body }] });
  assert.match(result.fails.join("\n"), /isn't a whole Sparkle appcast as appcast.py reads one/);
});

test("preflight skips MP4 existence only when checkVideo is false, and release.sh sets --skip-video-check only for --phase build", async () => {
  const dir = fixture({
    notes: "---\ndate: 2026-11-22\nheadline: A video release.\nvideo: absent-in-build-checkout\n---\n\n- A fix.\n",
  });
  const checked = await run({ version: "1.2.3", root: dir });
  assert.equal(checked.ok, false);
  assert.ok(checked.fails.some((msg) => /no apps\/site\/public\/release-videos\/absent-in-build-checkout\.mp4/.test(msg)));

  const skipped = await run({ version: "1.2.3", root: dir, checkVideo: false });
  assert.equal(skipped.ok, true, skipped.fails.join("\n"));

  const cliHelp = spawnSync("node", [tool, "--help"], { encoding: "utf8" });
  assert.equal(cliHelp.status, 0);
  assert.match(cliHelp.stdout, /--skip-video-check/);

  const releaseScript = readFileSync(join(root, "scripts/release/release.sh"), "utf8");
  assert.match(releaseScript, /\[ "\$phase" = build \] && preflight_args\+\=\(--skip-video-check\)/);
});
