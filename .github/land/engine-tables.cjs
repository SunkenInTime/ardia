const crypto = require("node:crypto");

const LAND = "land";
const BRANCH = /^engine-tables\/[0-9]+(?:-[0-9]+)?$/;
const PUBLISHER = "github-actions[bot]";
const PIN = "scripts/windows/engine/prebuilt.json";
const PINS_INI = "scripts/windows/engine/helium-pins.ini";
const TABLES = {
  "packages/ardiacore/prebuilt-engines.tsv": { platform: "mac-arm64", asset: "ArdiaCore-{k}.tar.xz" },
  "packages/ardiacore/prebuilt-engines-mac-x64.tsv": { platform: "mac-x64", asset: "ArdiaCore-{k}-mac-x64.tar.xz" },
  "packages/ardiacore/prebuilt-engines-linux.tsv": { platform: "linux-x64", asset: "ArdiaCore-{k}-linux-x64.tar.xz" },
  "packages/ardiacore/prebuilt-engines-linux-arm64.tsv": { platform: "linux-arm64", asset: "ArdiaCore-{k}-linux-arm64.tar.xz" },
};
const WINDOWS = { x64: "ardia-chromium-win-x64.zip", arm64: "ardia-chromium-win-arm64.zip" };
const ALLOWED = new Set([...Object.keys(TABLES), PIN]);
const ROW = /^([0-9a-f]{40})\t(engine-[0-9a-f]{12})\t([0-9a-f]{64})$/;
const SHA1 = /^[0-9a-f]{40}$/;
const SHA256 = /^[0-9a-f]{64}$/;

class Refused extends Error {}

function refuse(message) {
  throw new Refused(message);
}

function quoted(value) {
  return JSON.stringify(String(value).slice(0, 160));
}

function sha256(bytes) {
  return crypto.createHash("sha256").update(bytes).digest("hex");
}

function reader(github, { owner, repo }) {
  const at = { owner, repo };
  const orNull = (error) => {
    if (error.status === 404) return null;
    throw error;
  };
  return {
    compare: async (base, head) => (await github.rest.repos.compareCommitsWithBasehead({ ...at, basehead: `${base}...${head}`, per_page: 100 })).data,
    blob: async (sha) => Buffer.from((await github.rest.git.getBlob({ ...at, file_sha: sha })).data.content, "base64"),
    file: async (path, ref) => {
      const { data } = await github.rest.repos.getContent({ ...at, path, ref });
      if (data.type !== "file" || data.encoding !== "base64") refuse(`${path} can't be read at ${ref.slice(0, 12)}`);
      return Buffer.from(data.content, "base64");
    },
    release: (tag) => github.rest.repos.getReleaseByTag({ ...at, tag }).then(({ data }) => data, orNull),
    tag: (tag) => github.rest.git.getRef({ ...at, ref: `tags/${tag}` }).then(({ data }) => data.object, orNull),
    asset: async (id) => Buffer.from((await github.rest.repos.getReleaseAsset({ ...at, asset_id: id, headers: { accept: "application/octet-stream" } })).data),
  };
}

function appendedRows(path, before, after) {
  if (before.at(-1) !== 10 || after.length <= before.length || !after.subarray(0, before.length).equals(before)) refuse(`${path} changes or removes existing rows; only appended rows land on their own`);
  const added = after.subarray(before.length).toString("utf8");
  if (!added.endsWith("\n")) refuse(`${path} doesn't end in a newline`);
  const known = new Set(before.toString("utf8").split("\n").filter((line) => line && !line.startsWith("#")).map((line) => line.split("\t", 1)[0]));
  const { platform, asset } = TABLES[path];
  return added.slice(0, -1).split("\n").map((line) => {
    const match = ROW.exec(line);
    if (!match) refuse(`${path} adds a line that isn't a plain <key> <release> <SHA-256> row: ${quoted(line)}`);
    const [, key, tag, sha] = match;
    if (known.has(key)) refuse(`${path} already has a row for ${key.slice(0, 12)}`);
    known.add(key);
    if (tag !== `engine-${key.slice(0, 12)}`) refuse(`${path} names ${tag}, which isn't the release of key ${key.slice(0, 12)}`);
    return { platform, key, tag, sha, asset: asset.replace("{k}", key.slice(0, 12)) };
  });
}

function renderPin(pin) {
  const engine = (cpu) => `{ "asset": ${JSON.stringify(pin[cpu].asset)}, "sha256": ${JSON.stringify(pin[cpu].sha256)} }`;
  const fields = ["release", "chromium", "source", "key"].map((name) => `  "${name}": ${JSON.stringify(pin[name])},\n`).join("");
  return `{\n${fields}  "x64": ${engine("x64")},\n  "arm64": ${engine("arm64")}\n}\n`;
}

function parsePin(bytes) {
  try {
    const pin = JSON.parse(bytes.toString("utf8"));
    return Buffer.from(renderPin(pin)).equals(bytes) ? pin : null;
  } catch {
    return null;
  }
}

async function pinnedRows(read, before, after) {
  const pin = parsePin(after);
  const old = JSON.parse(before.toString("utf8"));
  if (!pin) refuse(`${PIN} isn't in the exact form windows_pin.py writes`);
  if (!SHA1.test(pin.key) || !SHA1.test(pin.source) || pin.release !== `windows-engine-${pin.key.slice(0, 12)}`) refuse(`${PIN} names a release, source or key that don't belong together`);
  if (pin.key === old.key) refuse(`${PIN} changes the pin of the key it already has`);
  const rows = Object.entries(WINDOWS).map(([cpu, asset]) => {
    if (pin[cpu].asset !== asset || !SHA256.test(pin[cpu].sha256)) refuse(`${PIN} names a wrong asset or SHA-256 for ${cpu}`);
    return { platform: `win-${cpu}`, key: pin.key, tag: pin.release, sha: pin[cpu].sha256, asset, source: pin.source };
  });
  if ((await read.compare(old.source, pin.source)).status !== "ahead") refuse(`${PIN} moves back from source ${old.source.slice(0, 12)} to ${pin.source.slice(0, 12)}`);
  const ini = (await read.file(PINS_INI, pin.source)).toString("utf8");
  const version = /^\[chromium\]\r?\n(?:(?!\[).*\n)*?version\s*=\s*([0-9.]+)\s*$/m.exec(ini)?.[1];
  if (!version || pin.chromium !== version) refuse(`${PIN} says Chromium ${quoted(pin.chromium)}, but ${pin.source.slice(0, 12)} builds ${version || "an unknown version"}`);
  return rows;
}

async function checkRelease(read, tag, mergeBase) {
  const release = await read.release(tag);
  if (!release || release.tag_name !== tag || release.draft !== false || release.prerelease !== true) refuse(`${tag} isn't a published prerelease`);
  if (release.author?.login !== PUBLISHER) refuse(`${tag} wasn't published by Engine CI`);
  const ref = await read.tag(tag);
  if (ref?.type !== "commit" || !SHA1.test(ref.sha)) refuse(`${tag}'s tag doesn't name a commit`);
  if (!["ahead", "identical"].includes((await read.compare(ref.sha, mergeBase)).status)) refuse(`${tag} was built from ${ref.sha.slice(0, 12)}, which isn't on main`);
  return { release, commit: ref.sha };
}

async function checkRow(read, row, { release, commit }, repoUrl) {
  const where = `${row.platform} ${row.key.slice(0, 12)}`;
  if (row.source && row.source !== commit) refuse(`${where}: source ${row.source.slice(0, 12)} isn't the commit ${row.tag} was built from`);
  const uploaded = (name) => {
    const found = release.assets.filter((asset) => asset.name === name);
    const [asset] = found;
    if (found.length !== 1 || asset.state !== "uploaded" || !(asset.size > 0)) refuse(`${where}: ${row.tag} has no finished ${name}`);
    if (asset.uploader?.login !== PUBLISHER) refuse(`${where}: ${name} wasn't uploaded by Engine CI`);
    if (asset.browser_download_url !== `${repoUrl}/releases/download/${row.tag}/${name}`) refuse(`${where}: ${name} isn't at the URL a build downloads`);
    return asset;
  };
  const archive = uploaded(row.asset);
  const marker = uploaded(`${row.asset}.published.json`);
  const bytes = await read.asset(marker.id);
  if (marker.digest !== `sha256:${sha256(bytes)}`) refuse(`${where}: ${marker.name} doesn't match its own digest`);
  let published = null;
  try {
    published = JSON.parse(bytes.toString("utf8"));
  } catch {
    refuse(`${where}: ${marker.name} isn't JSON`);
  }
  if (published?.key !== row.key || published.asset !== row.asset) refuse(`${where}: ${marker.name} is about another key or asset`);
  if (published.sha256 !== row.sha) refuse(`${where}: the table says SHA-256 ${row.sha}, ${marker.name} says ${quoted(published.sha256)}`);
  if (archive.digest !== `sha256:${row.sha}`) refuse(`${where}: GitHub's digest of ${row.asset} is ${quoted(archive.digest)}, not ${row.sha}`);
}

async function verify(read, { base, head, changed, repoUrl }) {
  const problems = [];
  const attempt = async (work) => {
    try {
      return await work();
    } catch (error) {
      if (!(error instanceof Refused)) throw error;
      problems.push(error.message);
      return null;
    }
  };
  const diff = await read.compare(base, head);
  const files = diff.files || [];
  const mergeBase = diff.merge_base_commit.sha;
  if (!Number.isInteger(changed) || files.length !== changed) return { rows: [], problems: [`GitHub listed ${files.length} changed files, but the PR has ${changed ?? "an unknown number"}: re-run this job once they agree`] };
  if (!files.length) return { rows: [], problems: ["it changes no engine table"] };
  for (const { filename, status } of files) {
    if (!ALLOWED.has(filename)) problems.push(`it changes ${quoted(filename)}, which isn't an engine table`);
    else if (status !== "modified") problems.push(`${filename} is ${status}, not modified`);
  }
  if (problems.length) return { rows: [], problems };
  const rows = [];
  for (const { filename, sha } of files) {
    const [before, after] = [await read.file(filename, mergeBase), await read.blob(sha)];
    rows.push(...((await attempt(() => (filename === PIN ? pinnedRows(read, before, after) : appendedRows(filename, before, after)))) || []));
  }
  const releases = new Map();
  for (const row of rows) {
    if (!releases.has(row.tag)) releases.set(row.tag, await attempt(() => checkRelease(read, row.tag, mergeBase)));
    const found = releases.get(row.tag);
    if (found) await attempt(() => checkRow(read, row, found, repoUrl));
  }
  return { rows, problems };
}

async function run({ github, context, core, read = reader(github, context.repo) }) {
  const { pull_request: pull, repository } = context.payload;
  if (!BRANCH.test(pull.head.ref) || pull.head.repo?.full_name !== repository.full_name) {
    core.info(`#${pull.number} isn't from an engine-tables/<run> branch of this repository: nothing to verify.`);
    return { action: "ignored" };
  }
  const head = pull.head.sha;
  const at = { ...context.repo };
  const live = async () => (await github.rest.pulls.get({ ...at, pull_number: pull.number })).data;
  const listed = await live();
  if (listed.head.sha !== head) {
    core.setFailed(`#${pull.number} is no longer at ${head.slice(0, 12)}: the run for its newest head decides, or re-run this job if that is the newest head.`);
    return { action: "moved" };
  }
  const { rows, problems } = await verify(read, { base: repository.default_branch, head, changed: listed.changed_files, repoUrl: `https://github.com/${repository.full_name}` });
  if (problems.length) {
    core.setFailed(`#${pull.number} can't land on its own:\n${problems.map((problem) => `- ${problem}`).join("\n")}`);
    return { action: "refused", problems };
  }
  for (const row of rows) core.info(`${row.platform} ${row.key} ${row.sha} matches ${row.tag}'s ${row.asset}.published.json`);
  const now = await live();
  if (now.state !== "open" || now.draft || now.head.sha !== head || now.base.ref !== repository.default_branch) {
    core.info(`#${pull.number} is verified at ${head.slice(0, 12)}, but it's closed, a draft, moved or not into ${repository.default_branch}: no label.`);
    return { action: "verified", rows };
  }
  if (now.labels.some(({ name }) => name === LAND)) return { action: "verified", rows };
  await github.rest.issues.addLabels({ ...at, issue_number: pull.number, labels: [LAND] });
  core.info(`#${pull.number} is verified at ${head.slice(0, 12)}: added \`${LAND}\`. The Land gate still decides when it's green.`);
  return { action: "labelled", rows };
}

module.exports = { ALLOWED, PIN, TABLES, WINDOWS, reader, renderPin, run, verify };
