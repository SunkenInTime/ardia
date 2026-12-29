const { requirePackage } = require("../../scripts/lib/packages.cjs");
const test = require("node:test");
const assert = require("node:assert/strict");
const crypto = require("node:crypto");
const fs = require("node:fs");
const path = require("node:path");
const YAML = requirePackage("yaml");
const tables = require("./engine-tables.cjs");

const ROOT = path.resolve(__dirname, "..", "..");
const REPO_URL = "https://github.com/ardia-browser/ardia";
const BOT = { login: "github-actions[bot]" };
const hex = (text, length = 40) => crypto.createHash("sha256").update(text).digest("hex").slice(0, length);
const [HEAD, MERGE_BASE, OLD_SOURCE, SOURCE] = ["head", "base", "old source", "source"].map((name) => hex(name));
const KEYS = { mac: hex("mac"), linux: hex("linux"), win: hex("win") };
const [MAC, MAC_X64, LINUX, LINUX_ARM64] = Object.keys(tables.TABLES);
const OLD_ROW = `${hex("old key")}\t0.2.33\t${hex("old archive", 64)}\n`;
const EXTRA = "scripts/release.sh";

function world() {
  const before = Object.fromEntries(Object.keys(tables.TABLES).map((file) => [file, `# engines\n${OLD_ROW}`]));
  const releases = {};
  const assets = {};
  const publish = (key, tag, asset) => {
    const sha = hex(`${tag}/${asset}`, 64);
    const release = (releases[tag] ||= { tag_name: tag, draft: false, prerelease: true, author: BOT, assets: [] });
    const upload = (name, digest, size) => {
      const entry = { id: Object.keys(assets).length + 1, name, size, state: "uploaded", digest: `sha256:${digest}`, uploader: BOT, browser_download_url: `${REPO_URL}/releases/download/${tag}/${name}` };
      release.assets.push(entry);
      assets[entry.id] = null;
      return entry;
    };
    upload(asset, sha, 1000);
    const bytes = Buffer.from(JSON.stringify({ key, asset, sha256: sha, run: "1-1" }));
    assets[upload(`${asset}.published.json`, hex(bytes, 64), bytes.length).id] = bytes;
    return sha;
  };
  const after = {};
  for (const [file, { platform, asset }] of Object.entries(tables.TABLES)) {
    const key = KEYS[platform.split("-")[0]];
    const tag = `engine-${key.slice(0, 12)}`;
    after[file] = `${before[file]}${key}\t${tag}\t${publish(key, tag, asset.replace("{k}", key.slice(0, 12)))}\n`;
  }
  const pin = (key, source, chromium, shaOf) => ({ release: `windows-engine-${key.slice(0, 12)}`, chromium, source, key, x64: { asset: tables.WINDOWS.x64, sha256: shaOf(tables.WINDOWS.x64) }, arm64: { asset: tables.WINDOWS.arm64, sha256: shaOf(tables.WINDOWS.arm64) } });
  before[tables.PIN] = tables.renderPin(pin(hex("old win"), OLD_SOURCE, "1.2.3.3", (asset) => hex(asset, 64)));
  const windows = pin(KEYS.win, SOURCE, "1.2.3.4", (asset) => publish(KEYS.win, `windows-engine-${KEYS.win.slice(0, 12)}`, asset));
  after[tables.PIN] = tables.renderPin(windows);
  const state = {
    before,
    after,
    windows,
    releases,
    assets,
    files: Object.keys(after).map((filename) => ({ filename, status: "modified", sha: filename })),
    tags: Object.fromEntries(Object.keys(releases).map((tag) => [tag, { type: "commit", sha: SOURCE }])),
    order: { [`${OLD_SOURCE}...${SOURCE}`]: "ahead", [`${SOURCE}...${MERGE_BASE}`]: "ahead" },
    ini: "[chromium]\nversion = 1.2.3.4\n\n[helium-chromium]\nversion = 9.9.9.9\n",
  };
  state.read = {
    compare: async (base, head) => (head === HEAD ? { files: state.files, merge_base_commit: { sha: MERGE_BASE } } : { status: state.order[`${base}...${head}`] || "diverged" }),
    blob: async (sha) => Buffer.from(state.after[sha]),
    file: async (file, ref) => {
      if (ref === SOURCE) return Buffer.from(state.ini);
      assert.equal(ref, MERGE_BASE);
      return Buffer.from(state.before[file]);
    },
    release: async (tag) => state.releases[tag] || null,
    tag: async (tag) => state.tags[tag] || null,
    asset: async (id) => state.assets[id],
  };
  state.release = (family) => state.releases[`${family === "win" ? "windows-" : ""}engine-${KEYS[family].slice(0, 12)}`];
  state.assetOf = (family, suffix) => state.release(family).assets.find(({ name }) => name.endsWith(suffix));
  state.remark = (family, suffix, change) => {
    const marker = state.assetOf(family, `${suffix}.published.json`);
    state.assets[marker.id] = Buffer.from(JSON.stringify({ ...JSON.parse(state.assets[marker.id]), ...change }));
    marker.digest = `sha256:${hex(state.assets[marker.id], 64)}`;
  };
  state.repin = (change) => {
    state.after[tables.PIN] = tables.renderPin({ ...state.windows, ...change });
  };
  return state;
}

const check = (state, changed = state.files.length) => tables.verify(state.read, { base: "main", head: HEAD, changed, repoUrl: REPO_URL });

test("a tables PR for all six platforms whose rows match their releases passes", async () => {
  const { rows, problems } = await check(world());
  assert.deepEqual(problems, []);
  assert.deepEqual(rows.map(({ platform }) => platform).sort(), ["linux-arm64", "linux-x64", "mac-arm64", "mac-x64", "win-arm64", "win-x64"]);
});

test("a PR for one platform passes too", async () => {
  const state = world();
  state.files = state.files.filter(({ filename }) => filename === LINUX);
  assert.deepEqual((await check(state)).problems, []);
});

const REFUSALS = {
  "a tampered SHA-256 in a table": [(s) => (s.after[LINUX] = s.after[LINUX].replace(/[0-9a-f]{64}\n$/, `${"0".repeat(64)}\n`)), /linux-x64 .*the table says SHA-256 0{64}/],
  "a tampered SHA-256 in the Windows pin": [(s) => s.repin({ arm64: { ...s.windows.arm64, sha256: "0".repeat(64) } }), /win-arm64 .*the table says SHA-256 0{64}/],
  "a file outside the five tables": [(s) => s.files.push({ filename: EXTRA, status: "modified", sha: EXTRA }), /"scripts\/release\.sh", which isn't an engine table/],
  "a new file named like a table": [(s) => s.files.push({ filename: "engine/prebuilt-engines-evil.tsv", status: "added", sha: "x" }), /which isn't an engine table/],
  "a deleted table": [(s) => (s.files[0].status = "removed"), /is removed, not modified/],
  "a table renamed onto another": [(s) => (s.files[0].status = "renamed"), /is renamed, not modified/],
  "an empty diff": [(s) => (s.files = []), /changes no engine table/],
  "no published.json": [(s) => (s.release("linux").assets = s.release("linux").assets.filter(({ name }) => !name.endsWith("linux-x64.tar.xz.published.json"))), /linux-x64 .*no finished .*published\.json/],
  "no release": [(s) => delete s.releases[s.release("mac").tag_name], /isn't a published prerelease/],
  "a draft release": [(s) => (s.release("mac").draft = true), /isn't a published prerelease/],
  "a release someone else published": [(s) => (s.release("mac").author = { login: "someone" }), /wasn't published by Engine CI/],
  "an archive someone else uploaded": [(s) => (s.assetOf("mac", "mac-x64.tar.xz").uploader = { login: "someone" }), /mac-x64 .*wasn't uploaded by Engine CI/],
  "an unfinished archive": [(s) => (s.assetOf("win", "x64.zip").state = "starter"), /win-x64 .*no finished/],
  "an archive at another URL": [(s) => (s.assetOf("win", "x64.zip").browser_download_url = "https://example.com/engine.zip"), /isn't at the URL/],
  "an archive replaced after publishing": [(s) => (s.assetOf("linux", "arm64.tar.xz").digest = `sha256:${"1".repeat(64)}`), /linux-arm64 .*GitHub's digest/],
  "a published.json that isn't the uploaded bytes": [(s) => (s.assets[s.assetOf("win", "arm64.zip.published.json").id] = Buffer.from("{}")), /doesn't match its own digest/],
  "a published.json for another key": [(s) => s.remark("win", "x64.zip", { key: KEYS.mac }), /about another key or asset/],
  "a published.json for another platform": [(s) => s.remark("linux", "x64.tar.xz", { asset: "other.tar.xz" }), /about another key or asset/],
  "a published.json with another SHA-256": [(s) => s.remark("linux", "x64.tar.xz", { sha256: "2".repeat(64) }), /published\.json says "2{64}"/],
  "a release built off main": [(s) => delete s.order[`${SOURCE}...${MERGE_BASE}`], /isn't on main/],
  "a removed row": [(s) => (s.after[MAC] = s.after[MAC].replace(OLD_ROW, "")), /changes or removes existing rows/],
  "an edited row": [(s) => (s.after[MAC] = s.after[MAC].replace("0.2.33", "0.2.34")), /changes or removes existing rows/],
  "a second row for a key": [(s) => (s.after[MAC] += s.after[MAC].split("\n").at(-2) + "\n"), /already has a row/],
  "a comment": [(s) => (s.after[MAC] += "# note\n"), /isn't a plain/],
  "a carried row with a built key": [(s) => (s.after[MAC] = s.after[MAC].replace(/\n$/, `\t${KEYS.linux}\n`)), /isn't a plain/],
  "no newline at the end": [(s) => (s.after[MAC] = s.after[MAC].trimEnd()), /doesn't end in a newline/],
  "a row for another key's release": [(s) => (s.after[LINUX_ARM64] = s.after[LINUX_ARM64].replace(`engine-${KEYS.linux.slice(0, 12)}`, `engine-${KEYS.mac.slice(0, 12)}`)), /isn't the release of key/],
  "a Mac row in the Intel table under a Linux key": [(s) => (s.after[MAC_X64] = s.after[LINUX]), /mac-x64 .*no finished/],
  "a Windows pin from an older source": [(s) => (s.order[`${OLD_SOURCE}...${SOURCE}`] = "behind"), /moves back from source/],
  "a Windows source the release wasn't built from": [(s) => (s.tags[s.release("win").tag_name].sha = MERGE_BASE, s.order[`${MERGE_BASE}...${MERGE_BASE}`] = "identical"), /isn't the commit .* was built from/],
  "a wrong Chromium version": [(s) => s.repin({ chromium: "1.2.3.5" }), /builds 1\.2\.3\.4/],
  "an extra field in the Windows pin": [(s) => (s.after[tables.PIN] = s.after[tables.PIN].replace("{\n", '{\n  "url": "https://example.com",\n')), /exact form/],
  "a Windows pin with swapped assets": [(s) => s.repin({ x64: s.windows.arm64, arm64: s.windows.x64 }), /wrong asset/],
  "a Windows pin that keeps its key": [(s) => (s.before[tables.PIN] = s.after[tables.PIN]), /the key it already has/],
};

for (const [name, [change, reason]] of Object.entries(REFUSALS)) {
  test(`refuses ${name}`, async () => {
    const state = world();
    change(state);
    const { problems } = await check(state);
    assert.ok(problems.some((problem) => reason.test(problem)), `${name}: ${JSON.stringify(problems)}`);
  });
}

function pullRun(state, { ref = "engine-tables/52063828802-1", repo = "ardia-browser/ardia", changed = state.files.length, first = {}, live = {} } = {}) {
  const added = [];
  const failed = [];
  const now = { state: "open", draft: false, head: { sha: HEAD }, base: { ref: "main" }, labels: [], changed_files: changed };
  const answers = [{ ...now, ...first }, { ...now, ...live }];
  const github = { rest: { pulls: { get: async () => ({ data: answers.shift() }) }, issues: { addLabels: async (call) => added.push(call) } } };
  const context = { repo: { owner: "ardia-browser", repo: "ardia" }, payload: { repository: { full_name: "ardia-browser/ardia", default_branch: "main" }, pull_request: { number: 7, head: { ref, sha: HEAD, repo: repo && { full_name: repo } } } } };
  const result = tables.run({ github, context, core: { info() {}, setFailed: (text) => failed.push(text) }, read: state.read });
  return result.then(({ action }) => ({ action, labels: added.flatMap(({ issue_number: number, labels }) => labels.map((label) => `${number}:${label}`)), failed }));
}

test("a verified PR gets `land`, and nothing else does", async () => {
  assert.deepEqual(await pullRun(world()), { action: "labelled", labels: ["7:land"], failed: [] });
  const tampered = world();
  tampered.files.push({ filename: EXTRA, status: "modified", sha: EXTRA });
  const refused = await pullRun(tampered);
  assert.deepEqual([refused.action, refused.labels, refused.failed.length], ["refused", [], 1]);
  for (const options of [{ repo: "someone/ardia" }, { repo: null }, { ref: "engine-tables/evil" }, { ref: "fix/engine-tables/1" }]) assert.deepEqual(await pullRun(world(), options), { action: "ignored", labels: [], failed: [] });
  for (const live of [{ head: { sha: hex("pushed") } }, { draft: true }, { state: "closed" }, { base: { ref: "release" } }, { labels: [{ name: "land" }] }]) assert.deepEqual(await pullRun(world(), { live }), { action: "verified", labels: [], failed: [] }, JSON.stringify(live));
});

test("a file list GitHub cut short never passes, whichever files it hides", async () => {
  const whole = world().files;
  for (const hidden of [[{ filename: EXTRA, status: "modified", sha: EXTRA }], []]) {
    const all = [...whole, ...hidden];
    for (let mask = 0; mask < 2 ** all.length - 1; mask += 1) {
      const state = world();
      state.files = all.filter((_, index) => mask & (1 << index));
      const { action, labels, failed } = await pullRun(state, { changed: all.length });
      assert.deepEqual([action, labels, failed.length], ["refused", [], 1], state.files.map(({ filename }) => filename).join(", "));
    }
  }
  for (const changed of [undefined, null, "5", 4, 6]) assert.match((await tables.verify(world().read, { base: "main", head: HEAD, changed, repoUrl: REPO_URL })).problems.join(), /GitHub listed 5 changed files/);
  assert.deepEqual(await pullRun(world(), { first: { head: { sha: hex("pushed") } } }).then(({ action, labels, failed }) => [action, labels, failed.length]), ["moved", [], 1]);
});

test("the comparison asks for full pages, so a page size that also cut files would still show every table", async () => {
  const files = [...world().files, { filename: EXTRA, status: "modified", sha: EXTRA }];
  const compareCommitsWithBasehead = async ({ basehead, per_page: size }) => {
    assert.equal(basehead, `main...${HEAD}`);
    return { data: { files: files.slice(0, size), merge_base_commit: { sha: MERGE_BASE } } };
  };
  const read = { ...world().read, compare: tables.reader({ rest: { repos: { compareCommitsWithBasehead } } }, { owner: "o", repo: "r" }).compare };
  const { problems } = await tables.verify(read, { base: "main", head: HEAD, changed: files.length, repoUrl: REPO_URL });
  assert.match(problems.join(), /"scripts\/release\.sh", which isn't an engine table/);
});

test("an unreadable GitHub answer fails the run instead of passing or labelling", async () => {
  const state = world();
  state.read.asset = async () => {
    throw Object.assign(new Error("Server Error"), { status: 502 });
  };
  await assert.rejects(pullRun(state), /Server Error/);
  const rest = { repos: { getReleaseByTag: async ({ tag }) => Promise.reject(Object.assign(new Error(tag), { status: tag === "gone" ? 404 : 500 })) } };
  const read = tables.reader({ rest }, { owner: "o", repo: "r" });
  assert.equal(await read.release("gone"), null);
  await assert.rejects(read.release("down"), /down/);
});

test("the tables, assets and pin format are the ones Engine CI publishes and main holds", () => {
  const current = fs.existsSync(path.join(ROOT, "engine/scripts/ci/tables_complete.py"));
  const sources = {
    "engine/prebuilt/macos-arm64.tsv": "packages/ardiacore/prebuilt-engines.tsv",
    "engine/prebuilt/macos-x64.tsv": "packages/ardiacore/prebuilt-engines-mac-x64.tsv",
    "engine/prebuilt/linux-x64.tsv": "packages/ardiacore/prebuilt-engines-linux.tsv",
    "engine/prebuilt/linux-arm64.tsv": "packages/ardiacore/prebuilt-engines-linux-arm64.tsv",
    "engine/windows/prebuilt.json": "scripts/windows/engine/prebuilt.json",
  };
  const source = (file) => current ? file : sources[file];
  const publisher = fs.readFileSync(path.join(ROOT, current ? "engine/scripts/ci/tables_complete.py" : "scripts/engine/ci/tables_complete.py"), "utf8");
  for (const [file, { platform, asset }] of Object.entries(tables.TABLES)) {
    assert.ok(publisher.includes(`"${platform}": "${source(file)}"`), file);
    assert.ok(publisher.includes(`"${platform}": ("engine", "${asset}")`), asset);
  }
  for (const [cpu, asset] of Object.entries(tables.WINDOWS)) assert.ok(publisher.includes(`"win-${cpu}": ("windows-engine", "${asset}")`), asset);
  assert.equal(tables.ALLOWED.size, 5);
  for (const file of tables.ALLOWED) assert.ok(fs.existsSync(path.join(ROOT, source(file))), file);
  const pin = fs.readFileSync(path.join(ROOT, source(tables.PIN)), "utf8").replace(/\r\n/g, "\n");
  assert.equal(tables.renderPin(JSON.parse(pin)), pin);
});

test("every push to an engine-tables branch is verified again, in a workflow whose failure the Land gate counts", () => {
  const doc = YAML.parse(fs.readFileSync(path.join(ROOT, ".github/workflows/pr-gate.yml"), "utf8"));
  const actions = ["opened", "reopened", "synchronize", "ready_for_review"];
  for (const action of actions) assert.ok(doc.on.pull_request_target.types.includes(action));
  assert.ok(doc.jobs.verify.if.includes(JSON.stringify(actions)));
  assert.ok(doc.jobs.verify.if.includes("startsWith(github.event.pull_request.head.ref, 'engine-tables/') && github.event.pull_request.head.repo.full_name == github.repository"));
});
