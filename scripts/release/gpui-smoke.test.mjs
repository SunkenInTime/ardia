import assert from "node:assert/strict";
import { spawnSync, spawn } from "node:child_process";
import { chmodSync, copyFileSync, mkdirSync, readFileSync, readdirSync, writeFileSync, statSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";
import { closedPath, refusedHere } from "../lib/closed-path.mjs";
import { testFolder } from "../lib/test-folder.mjs";

process.env.ARDIA_LSREGISTER = "/nonexistent/ardia-test-lsregister";

const portOf = (server) =>
  new Promise((resolve, reject) => {
    let stderr = "";
    server.stderr.on("data", (d) => (stderr += d));
    server.stdout.once("data", (d) => resolve(String(d).trim()));
    server.once("close", (code) => reject(new Error(`the test server exited (${code}) before it listened: ${stderr}`)));
  });

const root = join(dirname(fileURLToPath(import.meta.url)), "../..");
const smoke = join(root, ".claude/skills/release/scripts/gpui-smoke.sh");
const onMac = process.platform === "darwin";
const dir = testFolder("gpui-smoke-test-");
let ed25519 = "";
let publicKey = "";
let keyFile = "";

function prepare() {
  if (ed25519) return;
  ed25519 = join(dir, "ed25519");
  const built = spawnSync("swiftc", ["-O", join(root, ".claude/skills/release/scripts/ed25519.swift"), "-o", ed25519]);
  assert.equal(built.status, 0, String(built.stderr));
  keyFile = join(dir, "key");
  publicKey = spawnSync(ed25519, ["generate", keyFile], { encoding: "utf8" }).stdout.trim();
}

function appZip(name, extra) {
  const app = join(dir, name, "Ardia.app", "Contents");
  mkdirSync(app, { recursive: true });
  const keys = { CFBundleIdentifier: "com.ardia.browser", CFBundleExecutable: "Ardia", CFBundleVersion: "141", CFBundleShortVersionString: "0.2.49", SUPublicEDKey: publicKey, ...extra };
  writeFileSync(join(app, "Info.plist"), `<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict>${Object.entries(keys).map(([k, v]) => `<key>${k}</key><string>${v}</string>`).join("")}</dict></plist>`);
  mkdirSync(join(app, "MacOS"), { recursive: true });
  copyFileSync("/usr/bin/true", join(app, "MacOS", "Ardia"));
  const signed = spawnSync("codesign", ["--force", "--sign", "-", "-r=designated => identifier \"com.ardia.browser\"", join(dir, name, "Ardia.app")], { encoding: "utf8" });
  assert.equal(signed.status, 0, signed.stderr);
  const zip = join(dir, `${name}.zip`);
  assert.equal(spawnSync("ditto", ["-c", "-k", "--keepParent", join(dir, name, "Ardia.app"), zip]).status, 0);
  return zip;
}

function release(version, kind, { channel = "nightly", build = "150" } = {}) {
  const dist = join(dir, `dist-${version}-${kind}-${channel}`);
  mkdirSync(dist, { recursive: true });
  const zip = appZip(`new-${version}-${kind}-${channel}`, { CFBundleShortVersionString: version, CFBundleVersion: build, ...(kind === "gpui" ? { ArdiaMacApp: "gpui" } : {}) });
  spawnSync("cp", [zip, join(dist, `Ardia-${version}.zip`)]);
  const tag = channel === "stable" ? "" : `<sparkle:channel>${channel}</sparkle:channel>`;
  writeFileSync(join(dist, "appcast.xml"), `<rss xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle"><channel><item><sparkle:version>${build}</sparkle:version><sparkle:shortVersionString>${version}</sparkle:shortVersionString>${tag}<enclosure url="https://example.invalid/x.zip"/></item></channel></rss>`);
  return dist;
}

function publishedFeed(name, builds) {
  const items = builds.map(({ version, build, channel, kind }) => {
    const zip = appZip(`published-${name}-${version}`, { CFBundleShortVersionString: version, CFBundleVersion: String(build), ...(kind === "gpui" ? { ArdiaMacApp: "gpui" } : {}) });
    const signature = spawnSync(ed25519, ["sign", zip, keyFile], { encoding: "utf8" }).stdout.trim();
    const tag = channel === "stable" ? "" : `<sparkle:channel>${channel}</sparkle:channel>`;
    return `<item><sparkle:version>${build}</sparkle:version><sparkle:shortVersionString>${version}</sparkle:shortVersionString>${tag}<enclosure url="file://${zip}" length="${statSync(zip).size}" sparkle:edSignature="${signature}"/></item>`;
  });
  const feed = join(dir, `${name}.xml`);
  writeFileSync(feed, `<rss xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle"><channel>${items.join("\n")}</channel></rss>`);
  return `file://${feed}`;
}

const plan = (dist, version, feed, scope = "all") => spawnSync("bash", [smoke, dist, version], { encoding: "utf8", env: { ...process.env, GPUI_SMOKE_FEED: feed, GPUI_SMOKE_SCOPE: scope, GPUI_SMOKE_PLAN: "1" }, timeout: 120_000 });
const planLines = (out) => out.split("\n").filter((line) => line.startsWith("PLAN  "));
const rnStable = { version: "0.2.50", build: 141, channel: "stable", kind: "react-native" };
const gpuiNightly = { version: "0.2.51-nightly.5", build: 149, channel: "nightly", kind: "gpui" };

const run = (dist, version, feed) => spawnSync("bash", [smoke, dist, version], { encoding: "utf8", env: { ...process.env, GPUI_SMOKE_FEED: feed }, timeout: 120_000 });

test("a React Native release skips when the feed has no nightly yet; a GPUI release fails", { skip: !onMac && "needs a Mac" }, () => {
  prepare();
  const feed = join(dir, "stable-only.xml");
  writeFileSync(feed, `<rss xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle"><channel><item><sparkle:version>141</sparkle:version><sparkle:shortVersionString>0.2.49</sparkle:shortVersionString><enclosure url="file:///nonexistent.zip" length="1" sparkle:edSignature="x"/></item></channel></rss>`);
  const native = run(release("0.2.50", "react-native"), "0.2.50", `file://${feed}`);
  assert.equal(native.status, 0, native.stdout + native.stderr);
  assert.match(native.stdout, /SKIP {2}no published nightly/);
  const gpui = run(release("0.2.50-nightly.1", "gpui"), "0.2.50-nightly.1", `file://${feed}`);
  assert.notEqual(gpui.status, 0);
  assert.match(gpui.stderr, /no nightly to check the GPUI app against/);
});

test("a feed that isn't there yet skips a React Native release; a server error fails it", { skip: !onMac && "needs a Mac" }, async () => {
  prepare();
  const server = spawn("python3", ["-I", "-u", "-c", `
import http.server
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(404 if self.path.startswith("/missing") else 500)
        self.end_headers()
    def log_message(self, *a):
        pass
s = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
print(s.server_port, flush=True)
s.serve_forever()
`]);
  const port = await portOf(server);
  try {
    const dist = release("0.2.51", "react-native");
    const missing = await new Promise((resolve) => {
      const child = spawn("bash", [smoke, dist, "0.2.51"], { env: { ...process.env, GPUI_SMOKE_FEED: `http://127.0.0.1:${port}/missing.xml` } });
      let stdout = "";
      child.stdout.on("data", (d) => (stdout += d));
      child.on("close", (status) => resolve({ status, stdout }));
    });
    assert.equal(missing.status, 0, missing.stdout);
    assert.match(missing.stdout, /SKIP {2}no published appcast yet/);
    const broken = await new Promise((resolve) => {
      const child = spawn("bash", [smoke, dist, "0.2.51"], { env: { ...process.env, GPUI_SMOKE_FEED: `http://127.0.0.1:${port}/broken.xml` } });
      let stderr = "";
      child.stderr.on("data", (d) => (stderr += d));
      child.on("close", (status) => resolve({ status, stderr }));
    });
    assert.notEqual(broken.status, 0);
    assert.match(broken.stderr, /HTTP 500/);
  } finally {
    server.kill();
  }
});

test("the nightly's own zip is used even when its item lists the deltas first", { skip: !onMac && "needs a Mac" }, () => {
  prepare();
  const nightly = appZip("published-nightly", { CFBundleShortVersionString: "0.2.49-nightly.1", CFBundleVersion: "140" });
  const signature = spawnSync(ed25519, ["sign", nightly, keyFile], { encoding: "utf8" }).stdout.trim();
  const feed = join(dir, "deltas-first.xml");
  writeFileSync(feed, `<rss xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle"><channel><item><sparkle:version>140</sparkle:version><sparkle:shortVersionString>0.2.49-nightly.1</sparkle:shortVersionString><sparkle:channel>nightly</sparkle:channel>
<sparkle:deltas><enclosure url="file:///nonexistent.delta" sparkle:deltaFrom="139" length="5" sparkle:edSignature="AAAA"/></sparkle:deltas>
<enclosure url="file://${nightly}" length="${statSync(nightly).size}" sparkle:edSignature="${signature}"/></item></channel></rss>`);
  const result = run(release("0.2.50", "react-native"), "0.2.50", `file://${feed}`);
  assert.equal(result.status, 0, result.stdout + result.stderr);
  assert.match(result.stdout, /the newest nightly: 0\.2\.49-nightly\.1 \(build 140\), the react-native app/);
  assert.match(result.stdout, /SKIP {2}neither this release nor the newest nightly is the GPUI app/);
});

test("a feed that answers 200 with something other than an appcast, or is cut short, fails instead of skipping", { skip: !onMac && "needs a Mac" }, async () => {
  prepare();
  const server = spawn("python3", ["-I", "-u", "-c", `
import http.server
class H(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def do_GET(self):
        if self.path.startswith("/html"):
            body = b"<!doctype html><html><body>Sign in to continue</body></html>"
            self.send_response(200)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
        else:
            self.send_response(200)
            self.send_header("Content-Length", "4000")
            self.send_header("Connection", "close")
            self.end_headers()
            self.wfile.write(b"<rss><channel><item><sparkle:version>141</sparkle:version>")
            self.wfile.flush()
            self.close_connection = True
    def log_message(self, *a):
        pass
s = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
print(s.server_port, flush=True)
s.serve_forever()
`]);
  const port = await portOf(server);
  const smokeWith = (feed) =>
    new Promise((resolve) => {
      const child = spawn("bash", [smoke, dist, "0.2.52"], { env: { ...process.env, GPUI_SMOKE_FEED: feed } });
      let stdout = "";
      let stderr = "";
      child.stdout.on("data", (d) => (stdout += d));
      child.stderr.on("data", (d) => (stderr += d));
      child.on("close", (status) => resolve({ status, stdout, stderr }));
    });
  const dist = release("0.2.52", "react-native");
  try {
    const html = await smokeWith(`http://127.0.0.1:${port}/html.xml`);
    assert.notEqual(html.status, 0, html.stdout);
    assert.doesNotMatch(html.stdout, /SKIP/);
    assert.match(html.stderr, /isn't an appcast/);
    const cut = await smokeWith(`http://127.0.0.1:${port}/cut.xml`);
    assert.notEqual(cut.status, 0, cut.stdout);
    assert.doesNotMatch(cut.stdout, /SKIP/);
    assert.match(cut.stderr, /couldn't fetch the published appcast/);
  } finally {
    server.kill();
  }
});

test("a 404 whose transfer was cut short fails instead of skipping", { skip: !onMac && "needs a Mac" }, async () => {
  prepare();
  const server = spawn("python3", ["-I", "-u", "-c", `
import http.server
class H(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def do_GET(self):
        self.send_response(404)
        self.send_header("Content-Length", "4000")
        self.send_header("Connection", "close")
        self.end_headers()
        self.wfile.write(b"Not Fo")
        self.wfile.flush()
        self.close_connection = True
    def log_message(self, *a):
        pass
s = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
print(s.server_port, flush=True)
s.serve_forever()
`]);
  const port = await portOf(server);
  try {
    const dist = release("0.2.53", "react-native");
    const result = await new Promise((resolve) => {
      const child = spawn("bash", [smoke, dist, "0.2.53"], { env: { ...process.env, GPUI_SMOKE_FEED: `http://127.0.0.1:${port}/appcast.xml` } });
      let stdout = "";
      let stderr = "";
      child.stdout.on("data", (d) => (stdout += d));
      child.stderr.on("data", (d) => (stderr += d));
      child.on("close", (status) => resolve({ status, stdout, stderr }));
    });
    assert.notEqual(result.status, 0, result.stdout);
    assert.doesNotMatch(result.stdout, /SKIP/);
    assert.match(result.stderr, /curl exit 18/);
  } finally {
    server.kill();
  }
});

test("a nightly is found whatever prefix the appcast binds Sparkle's namespace to", { skip: !onMac && "needs a Mac" }, () => {
  prepare();
  const nightly = appZip("prefixed-nightly", { CFBundleShortVersionString: "0.2.49-nightly.2", CFBundleVersion: "142" });
  const signature = spawnSync(ed25519, ["sign", nightly, keyFile], { encoding: "utf8" }).stdout.trim();
  const feed = join(dir, "prefixed.xml");
  writeFileSync(feed, `<rss xmlns:sp="http://www.andymatuschak.org/xml-namespaces/sparkle"><channel><item><sp:version>142</sp:version><sp:shortVersionString>0.2.49-nightly.2</sp:shortVersionString><sp:channel>nightly</sp:channel>
<enclosure url="file://${nightly}" length="${statSync(nightly).size}" sp:edSignature="${signature}"/></item></channel></rss>`);
  const result = run(release("0.2.54", "react-native"), "0.2.54", `file://${feed}`);
  assert.equal(result.status, 0, result.stdout + result.stderr);
  assert.match(result.stdout, /the newest nightly: 0\.2\.49-nightly\.2 \(build 142\)/);
});

test("a GPUI stable is checked against the newest published stable, the React Native 0.2.50, never the newest nightly", { skip: !onMac && "needs a Mac" }, () => {
  prepare();
  const feed = publishedFeed("rn-stable-gpui-nightly", [gpuiNightly, rnStable]);
  const result = plan(release("0.2.51", "gpui", { channel: "stable" }), "0.2.51", feed);
  assert.equal(result.status, 0, result.stdout + result.stderr);
  assert.match(result.stdout, /the newest stable: 0\.2\.50 \(build 141\), the react-native app/, result.stdout + result.stderr);
  assert.doesNotMatch(result.stdout, /the newest nightly/);
  assert.match(result.stdout, /PASS {2}the GPUI app's appcast item is on the stable channel/);
  assert.deepEqual(planLines(result.stdout), [
    "PLAN  update-test.sh 0.2.50(react-native) 0.2.51(gpui) appcast.xml 0.2.51 as Ardia.app",
    "PLAN  update-test.sh 0.2.50(react-native) 0.2.51(gpui) appcast.xml 0.2.51 as Netnyahoo.app",
    "PLAN  delta-test.sh 0.2.50(react-native) dist-0.2.51-gpui-stable 0.2.51",
    "PLAN  carryover.sh 0.2.50(react-native) 0.2.51(gpui) --gpui",
    "PLAN  signed-carryover.sh 0.2.50(react-native) 0.2.51(gpui)",
  ]);
});

test("a GPUI stable after a GPUI stable updates from it, carries its data GPUI to GPUI, and still updates and carries over from the React Native stable the feed offers", { skip: !onMac && "needs a Mac" }, () => {
  prepare();
  const feed = publishedFeed("gpui-stable", [{ version: "0.2.52-nightly.1", build: 153, channel: "nightly", kind: "gpui" }, { version: "0.2.51", build: 152, channel: "stable", kind: "gpui" }, rnStable]);
  const result = plan(release("0.2.52", "gpui", { channel: "stable", build: "160" }), "0.2.52", feed);
  assert.equal(result.status, 0, result.stdout + result.stderr);
  assert.match(result.stdout, /the newest stable: 0\.2\.51 \(build 152\), the gpui app/, result.stdout + result.stderr);
  assert.match(result.stdout, /the newest stable are GPUI builds: data also comes from the newest stable, 0\.2\.51/);
  assert.match(result.stdout, /React Native data comes from the newest React Native stable the feed still offers, 0\.2\.50/);
  assert.match(result.stdout, /PASS {2}the GPUI app over the React Native stable keeps the bundle id, feed and update key/);
  assert.deepEqual(planLines(result.stdout).slice(2), [
    "PLAN  delta-test.sh 0.2.51(gpui) dist-0.2.52-gpui-stable 0.2.52",
    "PLAN  update-test.sh 0.2.50(react-native) 0.2.52(gpui) appcast.xml 0.2.52 as Ardia.app",
    "PLAN  carryover.sh 0.2.51(gpui) 0.2.52(gpui) --gpui-update",
    "PLAN  carryover.sh 0.2.50(react-native) 0.2.52(gpui) --gpui",
    "PLAN  signed-carryover.sh 0.2.50(react-native) 0.2.52(gpui)",
    "PLAN  signed-carryover.sh 0.2.51(gpui) 0.2.52(gpui)",
  ]);
});

test("a GPUI stable whose appcast item is on the nightly channel fails the channel check", { skip: !onMac && "needs a Mac" }, () => {
  prepare();
  const feed = publishedFeed("rn-stable-only", [rnStable]);
  const result = plan(release("0.2.51", "gpui", { channel: "nightly" }), "0.2.51", feed);
  assert.equal(result.status, 1, result.stdout + result.stderr);
  assert.match(result.stdout, /FAIL {2}the GPUI app's appcast item is on the stable channel {2}\(nightly\)/);
  assert.equal(result.stdout.match(/^FAIL/gm).length, 1, result.stdout);
});

test("a GPUI stable with no published stable to update from stops", { skip: !onMac && "needs a Mac" }, () => {
  prepare();
  const feed = publishedFeed("nightly-only", [gpuiNightly]);
  const result = plan(release("0.2.51", "gpui", { channel: "stable" }), "0.2.51", feed);
  assert.notEqual(result.status, 0);
  assert.match(result.stderr, /the published appcast has no stable to check the GPUI app against/);
});

test("a GPUI nightly keeps its checks: the newest nightly updates it and the React Native stable's data carries over", { skip: !onMac && "needs a Mac" }, () => {
  prepare();
  const feed = publishedFeed("nightly-track", [gpuiNightly, rnStable]);
  const result = plan(release("0.2.51-nightly.6", "gpui"), "0.2.51-nightly.6", feed);
  assert.equal(result.status, 0, result.stdout + result.stderr);
  assert.match(result.stdout, /the newest nightly: 0\.2\.51-nightly\.5 \(build 149\), the gpui app/, result.stdout + result.stderr);
  assert.match(result.stdout, /PASS {2}the GPUI app's appcast item is on the nightly channel/);
  assert.match(result.stdout, /the newest nightly is a GPUI build: data comes from the newest stable, 0\.2\.50/);
  assert.deepEqual(planLines(result.stdout), [
    "PLAN  update-test.sh 0.2.51-nightly.5(gpui) 0.2.51-nightly.6(gpui) appcast.xml 0.2.51-nightly.6 as Ardia.app",
    "PLAN  update-test.sh 0.2.51-nightly.5(gpui) 0.2.51-nightly.6(gpui) appcast.xml 0.2.51-nightly.6 as Netnyahoo.app",
    "PLAN  delta-test.sh 0.2.51-nightly.5(gpui) dist-0.2.51-nightly.6-gpui-nightly 0.2.51-nightly.6",
    "PLAN  carryover.sh 0.2.50(react-native) 0.2.51-nightly.6(gpui) --gpui",
    "PLAN  signed-carryover.sh 0.2.50(react-native) 0.2.51-nightly.6(gpui)",
  ]);
});

test("a GPUI nightly once stable is the GPUI app carries the newest nightly's data GPUI to GPUI", { skip: !onMac && "needs a Mac" }, () => {
  prepare();
  const feed = publishedFeed("gpui-everywhere", [{ version: "0.2.52-nightly.1", build: 153, channel: "nightly", kind: "gpui" }, { version: "0.2.51", build: 152, channel: "stable", kind: "gpui" }]);
  const result = plan(release("0.2.52-nightly.2", "gpui", { build: "154" }), "0.2.52-nightly.2", feed);
  assert.match(result.stdout, /the newest nightly and the newest stable are GPUI builds: data also comes from the newest nightly, 0\.2\.52-nightly\.1/, result.stdout + result.stderr);
  assert.match(result.stdout, /INFO {2}no React Native build among the published stables/);
  assert.deepEqual(planLines(result.stdout).slice(-2), [
    "PLAN  carryover.sh 0.2.52-nightly.1(gpui) 0.2.52-nightly.2(gpui) --gpui-update",
    "PLAN  signed-carryover.sh 0.2.52-nightly.1(gpui) 0.2.52-nightly.2(gpui)",
  ]);
});

test("a GPUI nightly while the newest nightly is still React Native carries data from that nightly, as before", { skip: !onMac && "needs a Mac" }, () => {
  prepare();
  const feed = publishedFeed("rn-nightly", [{ version: "0.2.50-nightly.5", build: 140, channel: "nightly", kind: "react-native" }, rnStable]);
  const result = plan(release("0.2.50-nightly.6", "gpui"), "0.2.50-nightly.6", feed);
  assert.match(result.stdout, /the newest nightly: 0\.2\.50-nightly\.5 \(build 140\), the react-native app/, result.stdout + result.stderr);
  assert.deepEqual(planLines(result.stdout).slice(3), [
    "PLAN  carryover.sh 0.2.50-nightly.5(react-native) 0.2.50-nightly.6(gpui) --gpui",
    "PLAN  signed-carryover.sh 0.2.50-nightly.5(react-native) 0.2.50-nightly.6(gpui)",
  ]);
});

test("delta-test.sh serves the whole zip when the React Native to GPUI stable built no delta, without failing", { skip: onMac ? refusedHere("it runs delta-test.sh past its own check for CI") : "needs a Mac" }, () => {
  prepare();
  const dist = release("0.2.51", "gpui", { channel: "stable", build: "152" });
  const old = join(dir, "delta-old", "Ardia.app", "Contents");
  mkdirSync(old, { recursive: true });
  writeFileSync(join(old, "Info.plist"), `<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>CFBundleVersion</key><string>141</string><key>CFBundleShortVersionString</key><string>0.2.50</string></dict></plist>`);
  const bin = closedPath(join(dir, "delta-bin"), ["awk", "dirname", "git", "mktemp", "python3", "rm"]);
  const result = spawnSync("/bin/bash", [join(root, ".claude/skills/release/scripts/delta-test.sh"), dirname(old), dist, "0.2.51"], {
    encoding: "utf8",
    env: { ...process.env, PATH: bin, GITHUB_ACTIONS: "true", SMOKE_REAL_IDENTITY: "1" },
    timeout: 60_000,
  });
  assert.equal(result.status, 0, result.stdout + result.stderr);
  assert.match(result.stdout, /INFO {2}0\.2\.51 has no delta from build 141, so the delta path isn't tested/);
});

test("a GPUI nightly after GPUI stables carries GPUI data from the nightly and React Native data from the stable the feed still offers", { skip: !onMac && "needs a Mac" }, () => {
  prepare();
  const feed = publishedFeed("nightly-rn-behind", [{ version: "0.2.52-nightly.1", build: 153, channel: "nightly", kind: "gpui" }, { version: "0.2.51", build: 152, channel: "stable", kind: "gpui" }, rnStable]);
  const result = plan(release("0.2.52-nightly.2", "gpui", { build: "154" }), "0.2.52-nightly.2", feed);
  assert.equal(result.status, 0, result.stdout + result.stderr);
  assert.deepEqual(planLines(result.stdout).slice(3), [
    "PLAN  carryover.sh 0.2.52-nightly.1(gpui) 0.2.52-nightly.2(gpui) --gpui-update",
    "PLAN  carryover.sh 0.2.50(react-native) 0.2.52-nightly.2(gpui) --gpui",
    "PLAN  signed-carryover.sh 0.2.50(react-native) 0.2.52-nightly.2(gpui)",
    "PLAN  signed-carryover.sh 0.2.52-nightly.1(gpui) 0.2.52-nightly.2(gpui)",
  ]);
  assert.ok(!planLines(result.stdout).some((line) => line.startsWith("PLAN  update-test.sh 0.2.50")), result.stdout);
});

function stubTools(name) {
  const repo = join(dir, name);
  const tools = join(repo, "release-scripts");
  mkdirSync(join(repo, "scripts/lib"), { recursive: true });
  mkdirSync(tools, { recursive: true });
  spawnSync("git", ["init", "-q", repo]);
  copyFileSync(join(root, "scripts/lib/releases.sh"), join(repo, "scripts/lib/releases.sh"));
  copyFileSync(join(root, "scripts/lib/launchservices.sh"), join(repo, "scripts/lib/launchservices.sh"));
  mkdirSync(join(repo, "scripts/release"), { recursive: true });
  copyFileSync(join(root, "scripts/release/shipped-engine.py"), join(repo, "scripts/release/shipped-engine.py"));
  for (const file of ["gpui-smoke.sh", "ed25519.swift", "appcast.py"]) copyFileSync(join(root, ".claude/skills/release/scripts", file), join(tools, file));
  const log = join(dir, `${name}-calls.log`);
  for (const tool of ["update-test.sh", "delta-test.sh", "carryover.sh", "signed-carryover.sh"]) {
    writeFileSync(join(tools, tool), `#!/bin/bash\nshown=()\nfor arg in "$@"; do if [ -f "$arg/Contents/Info.plist" ]; then shown+=("$(/usr/libexec/PlistBuddy -c "Print :CFBundleShortVersionString" "$arg/Contents/Info.plist")"); else shown+=("\${arg##*/}"); fi; done\ncase "$TMPDIR" in */ac-gpui-smoke.*) tmp=smoke ;; *) tmp="other:$TMPDIR" ;; esac\nprintf '%s %s tmp=%s name=%s\\n' "$(basename "$0")" "\${shown[*]}" "$tmp" "\${UPDATE_TEST_INSTALLED_NAME:-}" >> ${JSON.stringify(log)}\n`);
    chmodSync(join(tools, tool), 0o755);
  }
  return { tools, log };
}

function stubSignedCarry(tools, failing) {
  writeFileSync(join(tools, "signed-carryover.sh"), `#!/bin/bash\nold="$(/usr/libexec/PlistBuddy -c "Print :CFBundleShortVersionString" "$1/Contents/Info.plist")"\necho "INFO  $old restores to [\${SIGNED_CARRY_RESTORE-unset}]"\n[ "$old" != "${failing}" ] || { echo "FAIL  the key of $old"; exit 1; }\necho "PASS  the key of $old"\n`);
}

test("without GPUI_SMOKE_PLAN each check runs the real tool with the smoke's own TMPDIR, the install name and the published builds", { skip: !onMac && "needs a Mac" }, () => {
  prepare();
  const { tools, log } = stubTools("stub-repo");
  const feed = publishedFeed("real-step", [{ version: "0.2.52-nightly.1", build: 153, channel: "nightly", kind: "gpui" }, { version: "0.2.51", build: 152, channel: "stable", kind: "gpui" }, rnStable]);
  const result = spawnSync("bash", [join(tools, "gpui-smoke.sh"), release("0.2.52", "gpui", { channel: "stable", build: "160" }), "0.2.52"], { encoding: "utf8", env: { ...process.env, GPUI_SMOKE_FEED: feed, GPUI_SMOKE_PLAN: "", UPDATE_TEST_INSTALLED_NAME: "" }, timeout: 120_000 });
  assert.equal(result.status, 0, result.stdout + result.stderr);
  assert.doesNotMatch(result.stdout, /^PLAN/m);
  const calls = readFileSync(log, "utf8").trim().split("\n");
  assert.deepEqual(calls.slice(0, 3).sort(), [
    "delta-test.sh 0.2.51 dist-0.2.52-gpui-stable 0.2.52 tmp=smoke name=",
    "update-test.sh 0.2.51 0.2.52 appcast.xml 0.2.52 tmp=smoke name=Ardia.app",
    "update-test.sh 0.2.51 0.2.52 appcast.xml 0.2.52 tmp=smoke name=Netnyahoo.app",
  ]);
  assert.equal(calls[3], "update-test.sh 0.2.50 0.2.52 appcast.xml 0.2.52 tmp=smoke name=Ardia.app");
  assert.deepEqual(calls.slice(4).sort(), [
    "carryover.sh 0.2.50 0.2.52 --gpui tmp=smoke name=",
    "carryover.sh 0.2.51 0.2.52 --gpui-update tmp=smoke name=",
    "signed-carryover.sh 0.2.50 0.2.52 tmp=smoke name=",
    "signed-carryover.sh 0.2.51 0.2.52 tmp=smoke name=",
  ]);
  const signed = calls.filter((call) => call.startsWith("signed-carryover.sh"));
  assert.match(signed[0], /0\.2\.50 /, "the React Native check goes first, so the other one can't disturb it");

  const smoke = join(tools, "gpui-smoke.sh");
  const source = readFileSync(smoke, "utf8");
  assert.equal(source.match(/^signed_update_must_pass=[01]$/gm)?.length, 1, "one line turns the check on");
  const judged = (mustPass, failing) => {
    writeFileSync(smoke, source.replace(/^signed_update_must_pass=[01]$/m, `signed_update_must_pass=${mustPass}`));
    stubSignedCarry(tools, failing);
    return spawnSync("bash", [smoke, release("0.2.52", "gpui", { channel: "stable", build: "160" }), "0.2.52"], { encoding: "utf8", env: { ...process.env, GPUI_SMOKE_FEED: feed, GPUI_SMOKE_PLAN: "", GPUI_SMOKE_SCOPE: "carryover", UPDATE_TEST_INSTALLED_NAME: "", SIGNED_CARRY_RESTORE: "/the/workflow's/list" }, timeout: 120_000 });
  };
  const reported = judged(0, "0.2.51");
  assert.equal(reported.status, 0, reported.stdout + reported.stderr);
  assert.match(reported.stdout, /^FAIL {2}the key of 0\.2\.51\nINFO {2}REPORT ONLY: .*doesn't stop this release/m);
  assert.match(reported.stdout, /INFO {2}0\.2\.50 restores to \[\]/, "the React Native check hands the identity on to the next one");
  const required = judged(1, "0.2.51");
  assert.equal(required.status, 1, required.stdout + required.stderr);
  assert.doesNotMatch(required.stdout, /REPORT ONLY/);
  const reactNative = judged(0, "0.2.50");
  assert.equal(reactNative.status, 1, "the React Native check always stops a release");
  assert.match(reactNative.stdout, /^PASS {2}the key of 0\.2\.51$/m);
});

test("the React Native stable is found however many GPUI stables came after it", { skip: !onMac && "needs a Mac" }, () => {
  prepare();
  const gpuiStables = Array.from({ length: 7 }, (_, i) => ({ version: `0.2.${57 - i}`, build: 170 - i, channel: "stable", kind: "gpui" }));
  const feed = publishedFeed("many-gpui-stables", [...gpuiStables, rnStable]);
  const result = plan(release("0.2.58", "gpui", { channel: "stable", build: "180" }), "0.2.58", feed);
  assert.equal(result.status, 0, result.stdout + result.stderr);
  assert.match(result.stdout, /React Native data comes from the newest React Native stable the feed still offers, 0\.2\.50/);
  assert.deepEqual(planLines(result.stdout).slice(-4), [
    "PLAN  carryover.sh 0.2.57(gpui) 0.2.58(gpui) --gpui-update",
    "PLAN  carryover.sh 0.2.50(react-native) 0.2.58(gpui) --gpui",
    "PLAN  signed-carryover.sh 0.2.50(react-native) 0.2.58(gpui)",
    "PLAN  signed-carryover.sh 0.2.57(gpui) 0.2.58(gpui)",
  ]);
});

test("the early signed copy and final update together cover every stable and nightly smoke", { skip: !onMac && "needs a Mac" }, () => {
  prepare();
  const feed = publishedFeed("split", [gpuiNightly, { version: "0.2.51", build: 152, channel: "stable", kind: "gpui" }, rnStable]);
  for (const [channel, version] of [["stable", "0.2.60"], ["nightly", "0.2.60-nightly.1"]]) {
    const dist = release(version, "gpui", { channel, build: "170" });
    const early = testFolder("early-", dir);
    copyFileSync(join(dist, "Ardia-" + version + ".zip"), join(early, "notarize.zip"));
    const full = plan(dist, version, feed);
    const carry = plan(early, version, feed, "carryover");
    const updates = plan(dist, version, feed, "updates");
    for (const result of [full, carry, updates]) assert.equal(result.status, 0, result.stdout + result.stderr);
    assert.match(carry.stdout, /signed-carryover\.sh/);
    assert.doesNotMatch(carry.stdout, /update-test\.sh|delta-test\.sh/);
    assert.match(updates.stdout, /delta-test\.sh/);
    assert.doesNotMatch(updates.stdout, /carryover\.sh/);
    assert.deepEqual([...planLines(updates.stdout), ...planLines(carry.stdout)], planLines(full.stdout));
  }
});

const stableGpui = { version: "0.2.51", build: 152, channel: "stable", kind: "gpui" };
const nightlyGpui = { version: "0.2.52-nightly.1", build: 153, channel: "nightly", kind: "gpui" };
const nightlyNative = { version: "0.2.50-nightly.5", build: 140, channel: "nightly", kind: "react-native" };

test("the two carryover halves together plan exactly what carryover plans, whatever builds are published", { skip: !onMac && "needs a Mac" }, () => {
  prepare();
  const nightly = "0.2.61-nightly.9";
  const cases = [
    ["halves-all", nightly, [nightlyGpui, stableGpui, rnStable], 2, 2],
    ["halves-stable", "0.2.61", [nightlyGpui, stableGpui, rnStable], 2, 2],
    ["halves-no-native", nightly, [nightlyGpui, stableGpui], 2, 0],
    ["halves-native-nightly", nightly, [nightlyNative, rnStable], 0, 2],
    ["halves-native-nightly-gpui-stable", nightly, [nightlyNative, stableGpui, rnStable], 0, 2],
    ["halves-first-gpui-stable", "0.2.61", [rnStable], 0, 2],
    ["halves-native-stable", nightly, [gpuiNightly, rnStable], 0, 2],
  ];
  for (const [name, version, builds, gpuiCount, nativeCount] of cases) {
    const feed = publishedFeed(name, builds);
    const dist = release(version, "gpui", { channel: version === nightly ? "nightly" : "stable", build: "190" });
    const [whole, gpui, native] = ["carryover", "carryover-gpui", "carryover-rn"].map((scope) => plan(dist, version, feed, scope));
    for (const result of [whole, gpui, native]) assert.equal(result.status, 0, name + result.stdout + result.stderr);
    assert.equal(planLines(gpui.stdout).length, gpuiCount, name + gpui.stdout);
    assert.equal(planLines(native.stdout).length, nativeCount, name + native.stdout);
    assert.deepEqual([...planLines(gpui.stdout), ...planLines(native.stdout)].sort(), planLines(whole.stdout).sort(), name);
    assert.ok(planLines(gpui.stdout).every((line) => !line.includes("(react-native)")), name);
    assert.ok(planLines(native.stdout).every((line) => line.includes("(react-native)")), name);
    const passes = (result) => result.stdout.split("\n").filter((line) => line.startsWith("PASS  "));
    assert.ok(passes(whole).length >= 4, name);
    assert.deepEqual(passes(gpui), passes(whole), name);
    assert.deepEqual(passes(native), passes(whole), name);
    assert.equal(/INFO {2}no React Native build among the published stables/.test(native.stdout), nativeCount === 0, name);
    assert.equal(/INFO {2}.*so no GPUI data to carry over/.test(gpui.stdout), gpuiCount === 0, name);
    assert.doesNotMatch(gpui.stdout, /no React Native build/);
  }
});

test("each carryover half stops a release whose identity check fails, and an unknown half is refused", { skip: !onMac && "needs a Mac" }, () => {
  prepare();
  const feed = publishedFeed("halves-identity", [nightlyGpui, stableGpui, rnStable]);
  const dist = release("0.2.62-nightly.1", "gpui", { build: "100" });
  for (const scope of ["carryover-gpui", "carryover-rn"]) {
    const result = plan(dist, "0.2.62-nightly.1", feed, scope);
    assert.equal(result.status, 1, result.stdout + result.stderr);
    assert.match(result.stdout, /FAIL {2}the GPUI app has a higher build number/);
  }
  const unknown = plan(dist, "0.2.62-nightly.1", feed, "carryover-other");
  assert.notEqual(unknown.status, 0);
  assert.match(unknown.stderr, /unknown GPUI_SMOKE_SCOPE carryover-other/);
});

test("each carryover half runs only its own checks, restores the workflow's keychains and downloads only the builds it needs", { skip: !onMac && "needs a Mac" }, () => {
  prepare();
  const { tools, log } = stubTools("halves-repo");
  const feed = publishedFeed("halves-run", [nightlyGpui, stableGpui, rnStable]);
  const dist = release("0.2.63-nightly.1", "gpui", { build: "190" });
  const half = (scope, failing, published = feed) => {
    stubSignedCarry(tools, failing);
    writeFileSync(log, "");
    const cache = testFolder("halves-zips-", dir);
    const result = spawnSync("bash", [join(tools, "gpui-smoke.sh"), dist, "0.2.63-nightly.1"], { encoding: "utf8", env: { ...process.env, GPUI_SMOKE_FEED: published, GPUI_SMOKE_PLAN: "", GPUI_SMOKE_SCOPE: scope, GPUI_SMOKE_ZIP_CACHE: cache, UPDATE_TEST_INSTALLED_NAME: "", SIGNED_CARRY_RESTORE: "/the/workflow's/list" }, timeout: 120_000 });
    return {
      ...result,
      calls: readFileSync(log, "utf8").split("\n").filter(Boolean),
      signed: result.stdout.split("\n").filter((line) => line.includes(" restores to ")),
      zips: readdirSync(cache).sort(),
    };
  };
  const gpui = half("carryover-gpui", "none");
  assert.equal(gpui.status, 0, gpui.stdout + gpui.stderr);
  assert.deepEqual(gpui.calls, ["carryover.sh 0.2.52-nightly.1 0.2.63-nightly.1 --gpui-update tmp=smoke name="]);
  assert.deepEqual(gpui.signed, ["INFO  0.2.52-nightly.1 restores to [/the/workflow's/list]"]);
  assert.deepEqual(gpui.zips, ["build-153.zip"]);
  const native = half("carryover-rn", "none");
  assert.equal(native.status, 0, native.stdout + native.stderr);
  assert.deepEqual(native.calls, ["carryover.sh 0.2.50 0.2.63-nightly.1 --gpui tmp=smoke name="]);
  assert.deepEqual(native.signed, ["INFO  0.2.50 restores to [/the/workflow's/list]"]);
  assert.deepEqual(native.zips, ["build-141.zip", "build-153.zip"]);

  const reported = half("carryover-gpui", "0.2.52-nightly.1");
  assert.equal(reported.status, 0, reported.stdout + reported.stderr);
  assert.match(reported.stdout, /INFO {2}REPORT ONLY: /);
  const stopped = half("carryover-rn", "0.2.50");
  assert.equal(stopped.status, 1, stopped.stdout + stopped.stderr);

  const nothing = half("carryover-rn", "none", publishedFeed("halves-run-no-native", [nightlyGpui, stableGpui]));
  assert.equal(nothing.status, 0, nothing.stdout + nothing.stderr);
  assert.match(nothing.stdout, /INFO {2}no React Native build among the published stables/);
  assert.deepEqual([nothing.calls, nothing.signed], [[], []]);
});
