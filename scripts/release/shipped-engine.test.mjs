import assert from "node:assert/strict";
import { spawnSync, spawn } from "node:child_process";
import { writeFileSync, readFileSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";
import { testFolder } from "../lib/test-folder.mjs";

const portOf = (server) =>
  new Promise((resolve, reject) => {
    let stderr = "";
    server.stderr.on("data", (d) => (stderr += d));
    server.stdout.once("data", (d) => resolve(String(d).trim()));
    server.once("close", (code) => reject(new Error(`the test server exited (${code}) before it listened: ${stderr}`)));
  });

const script = join(dirname(fileURLToPath(import.meta.url)), "shipped-engine.py");
const dir = testFolder("shipped-engine-");
const plist = (version) =>
  `<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>CFBundleShortVersionString</key><string>${version}</string></dict></plist>`;
const FRAMEWORK = "Ardia.app/Contents/Frameworks/Chromium Framework.framework/Versions/C/Resources/Info.plist";

function zip(name, files) {
  const out = join(dir, name);
  const made = spawnSync("python3", ["-I", "-c", `
import json, sys, zipfile
with zipfile.ZipFile(sys.argv[1], "w", zipfile.ZIP_DEFLATED) as z:
    for path, body in json.loads(sys.argv[2]).items():
        z.writestr(path, body)
`, out, JSON.stringify(files)]);
  assert.equal(made.status, 0, String(made.stderr));
  return out;
}

const run = (...args) => spawnSync("python3", ["-I", script, ...args], { encoding: "utf8" });
const refused = (result, pattern) => {
  assert.equal(result.status, 2, `${result.stdout}${result.stderr}`);
  assert.match(result.stderr, pattern);
  assert.doesNotMatch(result.stderr, /Traceback/);
};

test("a release zip gives the Chromium version its framework shipped", () => {
  const good = zip("good.zip", { "Ardia.app/Contents/Info.plist": "x", [FRAMEWORK]: plist("158.0.8127.88") });
  const result = run("--zip", good);
  assert.equal(result.status, 0, result.stderr);
  assert.equal(result.stdout.trim(), "158.0.8127.88");
});

test("a zip that holds Netnyahoo.app, as 0.2.49 and earlier do, is read the same way", () => {
  const legacy = zip("netnyahoo-named.zip", {
    "Netnyahoo.app/Contents/Info.plist": "x",
    "Netnyahoo.app/Contents/Frameworks/Chromium Framework.framework/Versions/C/Resources/Info.plist": plist("158.0.8127.88"),
  });
  const result = run("--zip", legacy);
  assert.equal(result.status, 0, result.stderr);
  assert.equal(result.stdout.trim(), "158.0.8127.88");
});

test("--app-kind reads which Mac app a release zip holds from its Info.plist alone", () => {
  const info = (extra) => `<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>com.ardia.browser</string>${extra}</dict></plist>`;
  const gpui = run("--app-kind", zip("kind-gpui.zip", { "Ardia.app/Contents/Info.plist": info("<key>ArdiaMacApp</key><string>gpui</string>"), [FRAMEWORK]: plist("158.0.8127.88") }));
  assert.equal(gpui.status, 0, gpui.stderr);
  assert.equal(gpui.stdout.trim(), "gpui");
  const native = run("--app-kind", zip("kind-rn.zip", { "Netnyahoo.app/Contents/Info.plist": info(""), "Netnyahoo.app/Contents/Resources/main.jsbundle": "x" }));
  assert.equal(native.status, 0, native.stderr);
  assert.equal(native.stdout.trim(), "react-native");
  refused(run("--app-kind", zip("kind-none.zip", { "a.txt": "a" })), /holds 0 apps' Info\.plist, not one/);
  refused(run("--app-kind", zip("kind-two.zip", { "A.app/Contents/Info.plist": info(""), "B.app/Contents/Info.plist": info("") })), /holds 2 apps' Info\.plist/);
  refused(run("--app-kind", zip("kind-bad.zip", { "Ardia.app/Contents/Info.plist": "not a plist" })), /doesn't parse/);
});

test("a version that isn't a Chromium version is refused", () => {
  refused(run("--zip", zip("odd.zip", { [FRAMEWORK]: plist("158.0") })), /not a Chromium version/);
  refused(run("--zip", zip("text.zip", { [FRAMEWORK]: plist("158.0.8127.88; rm -rf /") })), /not a Chromium version/);
});

test("a zip without the framework, a cut-short zip and a non-zip are refused with a message", () => {
  refused(run("--zip", zip("none.zip", { "a.txt": "a" })), /holds no Chromium Framework/);
  const good = readFileSync(zip("cut.zip", { [FRAMEWORK]: plist("158.0.8127.88") }));
  const cut = join(dir, "cut-short.zip");
  writeFileSync(cut, good.subarray(0, good.length - 30));
  refused(run("--zip", cut), /end of central directory|cut short|comment length|doesn't fit|runs past/);
  const junk = join(dir, "junk.zip");
  writeFileSync(junk, Buffer.alloc(4096, 7));
  refused(run("--zip", junk), /not a zip/);
});

test("a ZIP64 end record is refused", () => {
  const good = readFileSync(zip("z64.zip", { [FRAMEWORK]: plist("158.0.8127.88") }));
  const at = good.lastIndexOf(Buffer.from("PK\x05\x06", "latin1"));
  const forged = Buffer.from(good);
  forged.writeUInt32LE(0xffffffff, at + 16);
  const path = join(dir, "forged64.zip");
  writeFileSync(path, forged);
  refused(run("--zip", path), /ZIP64/);
});

test("a plist entry that inflates past the cap is refused", () => {
  const out = join(dir, "big.zip");
  const made = spawnSync("python3", ["-I", "-c", `
import sys, zipfile
body = sys.argv[3] + " " * (2 * 1024 * 1024)
with zipfile.ZipFile(sys.argv[1], "w", zipfile.ZIP_DEFLATED) as z:
    z.writestr(sys.argv[2], body)
`, out, FRAMEWORK, plist("158.0.8127.88")]);
  assert.equal(made.status, 0, String(made.stderr));
  refused(run("--zip", out), /cap|another size/);
});

test("a server that ignores Range is refused, not read whole", async () => {
  const served = zip("served.zip", { [FRAMEWORK]: plist("158.0.8127.88") });
  const server = spawn("python3", ["-I", "-u", "-c", `
import http.server, sys
body = open(sys.argv[1], "rb").read()
class Whole(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def log_message(self, *a):
        pass
s = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Whole)
print(s.server_port, flush=True)
s.serve_forever()
`, served]);
  const port = await portOf(server);
  try {
    const result = await new Promise((resolve) => {
      const child = spawn("python3", ["-I", script, "--zip", `http://127.0.0.1:${port}/served.zip`]);
      let stderr = "";
      child.stderr.on("data", (d) => (stderr += d));
      child.on("close", (status) => resolve({ status, stderr, stdout: "" }));
    });
    refused(result, /not 206/);
  } finally {
    server.kill();
  }
});

test("an appcast picks the newest build's zip, and a missing feed is a message", () => {
  const feed = join(dir, "feed.xml");
  writeFileSync(feed, `<rss xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle"><channel>
<item><sparkle:version>140</sparkle:version><sparkle:shortVersionString>0.2.49-nightly.1</sparkle:shortVersionString><enclosure url="https://example.invalid/a.zip"/></item>
</channel></rss>`);
  const none = run(feed, "--exclude", "0.2.49-nightly.1");
  assert.equal(none.status, 1);
  refused(run(join(dir, "missing.xml")), /couldn't read it/);
});

test("the newest item's own zip is chosen even when it lists its deltas first", () => {
  const feed = join(dir, "deltas-first.xml");
  writeFileSync(feed, `<rss xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle"><channel><item><sparkle:version>141</sparkle:version><sparkle:shortVersionString>0.2.49</sparkle:shortVersionString>
<sparkle:deltas><enclosure url="https://example.invalid/Ardia141-140.delta" sparkle:deltaFrom="140"/></sparkle:deltas>
<enclosure url="https://example.invalid/Ardia-0.2.49.zip" length="1"/></item></channel></rss>`);
  const picked = spawnSync("python3", ["-I", "-c", `
import importlib.util, sys
spec = importlib.util.spec_from_file_location("shipped", sys.argv[1])
shipped = importlib.util.module_from_spec(spec)
spec.loader.exec_module(shipped)
print(shipped.newest_release(sys.argv[2], ""))
`, script, feed], { encoding: "utf8" });
  assert.equal(picked.status, 0, picked.stderr);
  assert.equal(picked.stdout.trim(), "(141, '0.2.49', 'https://example.invalid/Ardia-0.2.49.zip')");
});

test("a framework plist that isn't well-formed XML is refused with a message", () => {
  const broken = zip("broken-plist.zip", { [FRAMEWORK]: `<?xml version="1.0"?><plist version="1.0"><dict><key>CFBundleShortVersionString</key><string>158` });
  refused(run("--zip", broken), /doesn't parse/);
});

test("an entry count in the end record that the directory doesn't hold is refused before the plist is read", () => {
  const good = readFileSync(zip("count.zip", { [FRAMEWORK]: plist("158.0.8127.88"), "Ardia.app/Contents/Info.plist": "x" }));
  const at = good.lastIndexOf(Buffer.from("PK\x05\x06", "latin1"));
  const forged = Buffer.from(good);
  forged.writeUInt16LE(3, at + 8);
  forged.writeUInt16LE(3, at + 10);
  const path = join(dir, "count-forged.zip");
  writeFileSync(path, forged);
  refused(run("--zip", path), /holds 2 entries, its end record says 3/);
});

test("a range answer cut short mid-chunk is refused with a message", async () => {
  const served = zip("chunked.zip", { [FRAMEWORK]: plist("158.0.8127.88") });
  const server = spawn("python3", ["-I", "-u", "-c", `
import http.server, re, sys
body = open(sys.argv[1], "rb").read()
class Cut(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def do_GET(self):
        start, end = map(int, re.match(r"bytes=(\\d+)-(\\d+)", self.headers["Range"]).groups())
        part = body[start:end + 1]
        self.send_response(206)
        self.send_header("Content-Range", f"bytes {start}-{end}/{len(body)}")
        self.send_header("Transfer-Encoding", "chunked")
        self.send_header("Connection", "close")
        self.end_headers()
        if start == 0 and end == 0:
            self.wfile.write(b"%x\\r\\n" % len(part) + part + b"\\r\\n0\\r\\n\\r\\n")
        else:
            self.wfile.write(b"%x\\r\\n" % (len(part) + 100) + part)
        self.wfile.flush()
        self.close_connection = True
    def log_message(self, *a):
        pass
s = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Cut)
print(s.server_port, flush=True)
s.serve_forever()
`, served]);
  const port = await portOf(server);
  try {
    const result = await new Promise((resolve) => {
      const child = spawn("python3", ["-I", script, "--zip", `http://127.0.0.1:${port}/chunked.zip`]);
      let stderr = "";
      child.stderr.on("data", (d) => (stderr += d));
      child.on("close", (status) => resolve({ status, stderr, stdout: "" }));
    });
    refused(result, /cut its answer short/);
  } finally {
    server.kill();
  }
});

test("a framework plist whose values don't parse is refused with a message, not a traceback", () => {
  const badDate = zip("bad-date.zip", { [FRAMEWORK]: `<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>Built</key><date>not a date</date><key>CFBundleShortVersionString</key><string>158.0.8127.88</string></dict></plist>` });
  refused(run("--zip", badDate), /doesn't parse/);
  const badInteger = zip("bad-integer.zip", { [FRAMEWORK]: `<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>N</key><integer>twelve</integer></dict></plist>` });
  refused(run("--zip", badInteger), /doesn't parse/);
});

test("the feed is read by Sparkle's namespace, whatever prefix it is bound to", () => {
  const feed = join(dir, "prefixed.xml");
  writeFileSync(feed, `<rss xmlns:sp="http://www.andymatuschak.org/xml-namespaces/sparkle"><channel>
<item><sp:version>140</sp:version><sp:shortVersionString>0.2.48</sp:shortVersionString><enclosure url="https://example.invalid/old.zip"/></item>
<item><sp:version>141</sp:version><sp:shortVersionString>0.2.49</sp:shortVersionString><enclosure url="https://example.invalid/new.zip"/></item>
</channel></rss>`);
  const picked = spawnSync("python3", ["-I", "-c", `
import importlib.util, sys
spec = importlib.util.spec_from_file_location("shipped", sys.argv[1])
shipped = importlib.util.module_from_spec(spec)
spec.loader.exec_module(shipped)
print(shipped.newest_release(sys.argv[2], ""))
`, script, feed], { encoding: "utf8" });
  assert.equal(picked.status, 0, picked.stderr);
  assert.equal(picked.stdout.trim(), "(141, '0.2.49', 'https://example.invalid/new.zip')");
  refused(run(join(dir, "missing-again.xml")), /couldn't read it/);
  const html = join(dir, "html.xml");
  writeFileSync(html, "<html><body>sign in</body></html>");
  refused(run(html), /not <rss>/);
});
