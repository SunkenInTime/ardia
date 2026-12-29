#!/usr/bin/env node
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, symlinkSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const HELP = `Sidebar drop differential: every drop case GPUI enumerates, replayed in the old TypeScript app.

  node crates/state/tests/state_diff/drops.mjs [--cases cases.json] [--tree <cargo workspace>]
       [--target-dir <dir>] [--old <apps/browser dir>] [--main-repo ~/ardia] [--out /tmp/drop-diff]

--cases defaults to running the ignored dump_drop_cases test in ardia-ui.
Each case sets a scene up with state_diff ops, drags one source to one target, and compares both apps' state.
A difference fails unless drops-deliberate.json names it. Writes report.json and report.md to --out.`;

const here = dirname(fileURLToPath(import.meta.url));
const argv = process.argv.slice(2);
if (argv.includes("--help")) {
  console.log(HELP);
  process.exit(0);
}
const opt = (name, fallback) => {
  const i = argv.indexOf(`--${name}`);
  return i >= 0 ? argv[i + 1] : fallback;
};
const tree = resolve(opt("tree", join(here, "../../../..")));
const out = resolve(opt("out", "/tmp/drop-diff"));
const mainRepo = resolve(opt("main-repo", join(homedir(), "ardia")));
const oldDir = resolve(opt("old", join(out, "old/apps/browser")));

function snapshotOldApp() {
  if (existsSync(join(oldDir, "src/test-loader.mjs"))) return;
  const root = resolve(oldDir, "../..");
  mkdirSync(root, { recursive: true });
  const archive = spawnSync("sh", ["-c", `git -C "${mainRepo}" archive 74d73a9c2a6bd77466b49c2bb2dcdaf2653caee6 apps/browser packages package.json | tar -x -C "${root}"`], { stdio: "inherit" });
  if (archive.status !== 0) throw new Error("could not snapshot the old app");
  for (const [from, to] of [
    [join(mainRepo, "node_modules"), join(root, "node_modules")],
    [join(mainRepo, "apps/browser/node_modules"), join(oldDir, "node_modules")],
  ])
    if (existsSync(from) && !existsSync(to)) symlinkSync(from, to);
}

function dumpCases() {
  const given = opt("cases");
  if (given) return resolve(given);
  const file = join(out, "cases.json");
  const run = spawnSync("cargo", ["test", "-p", "ui", "--lib", "dump_drop_cases", "--", "--ignored", "-q"], {
    cwd: tree,
    env: { ...process.env, DROP_CASES_OUT: file, CARGO_TARGET_DIR: resolve(opt("target-dir", join(tree, "target/drop-diff"))) },
    stdio: ["ignore", "inherit", "inherit"],
  });
  if (run.status !== 0) throw new Error("dump_drop_cases failed");
  return file;
}

if (!process.env.DROP_DIFF_CHILD) {
  mkdirSync(out, { recursive: true });
  snapshotOldApp();
  const cases = dumpCases();
  const child = spawnSync(process.execPath, ["--no-warnings", "--import", join(oldDir, "src/test-loader.mjs"), fileURLToPath(import.meta.url), ...argv, "--cases", cases], {
    cwd: oldDir,
    stdio: "inherit",
    env: { ...process.env, DROP_DIFF_CHILD: "1" },
  });
  process.exit(child.status ?? 1);
}

const { loadOldApp } = await import(pathToFileURL(join(here, "old_app.mjs")).href);
const old = await loadOldApp(pathToFileURL(join(oldDir, "src/")).href);
const { resolveDrop } = await import(old.at("state/drag/drops.ts"));
const { dropTabOnRow } = await import(old.at("state/splits/actions.ts"));
const { splitsOnRow } = await import(old.at("state/splits/lanes.ts"));
const { splitOf, splitTabIdsOf } = await import(old.at("state/splits/splits.ts"));
const cases = JSON.parse(readFileSync(opt("cases"), "utf8"));
const deliberate = JSON.parse(readFileSync(join(here, "drops-deliberate.json"), "utf8")).deliberate;

function windowOrder(s) {
  const at = new Map();
  let i = 0;
  for (const w of s.windowOrder) for (const t of s.windows[w]?.tabIds ?? []) at.set(t, i++);
  return (ids) => [...ids].sort((a, b) => (at.get(a) ?? Infinity) - (at.get(b) ?? Infinity));
}

function oldDrop(sess, c) {
  const s = sess.state();
  const t = (label) => sess.idOf("t", label);
  const ordered = windowOrder(s);
  const src = c.source;
  let dragged;
  let source;
  if (src.kind === "row" || src.kind === "tile") {
    dragged = [t(src.t)];
    source = { kind: "tab" };
  } else if (src.kind === "split") {
    dragged = splitTabIdsOf(splitOf(s, t(src.t))) ?? [t(src.t)];
    source = { kind: "split" };
  } else {
    const g = sess.idOf("g", src.g);
    dragged = ordered(s.groups[g].tabIds);
    source = { kind: "group", groupId: g };
  }
  const firstTab = (child) => {
    if (!child) return null;
    if (child.row) {
      const lead = t(child.row);
      const panes = splitTabIdsOf(splitOf(s, lead)) ?? [lead];
      return panes.find((id) => !dragged.includes(id)) ?? null;
    }
    const g = sess.idOf("g", child.group);
    return ordered(s.groups[g]?.tabIds ?? []).find((id) => !dragged.includes(id)) ?? null;
  };
  const target = c.target;
  if (target.hold) return { reach: false, why: "the old app has no hold to group" };
  if (target.split) {
    const row = t(target.split);
    if (source.kind !== "tab" || !splitsOnRow(s, dragged[0], row)) return { reach: false, why: "splitsOnRow refuses" };
    const drop = resolveDrop(s, source, { zone: "split", targetId: row, side: target.side });
    if (drop.type !== "split") return { reach: false, why: `resolveDrop ${drop.type}` };
    const made = dropTabOnRow(dragged[0], row, target.side);
    return { reach: true, drop: made ? "split" : "split refused" };
  }
  let spot;
  if (target.folder) spot = { zone: "folder", ontoId: t(target.folder) };
  else {
    const { in: where, before } = target.gap;
    const beforeId = firstTab(before);
    if (where === "tiles") spot = { zone: "tiles", beforeId };
    else if (where === "pinned") spot = { zone: "pinnedRows", beforeId };
    else if (where === "list") spot = { zone: "list", beforeId };
    else spot = { zone: "group", groupId: sess.idOf("g", where.slice(2)), beforeId };
  }
  const drop = resolveDrop(s, source, spot);
  if (drop.type === "none") return { reach: false, why: `resolveDrop none for ${spot.zone}` };
  s.dropTabs(dragged, drop);
  return { reach: true, drop: drop.type };
}

function diffPaths(a, b, path = "", acc = []) {
  if (a === b) return acc;
  if (path.endsWith(".entries") && (a == null || b == null)) return acc;
  if (typeof a !== "object" || typeof b !== "object" || a === null || b === null || Array.isArray(a) !== Array.isArray(b)) {
    acc.push(path);
    return acc;
  }
  if (Array.isArray(a) && a.length !== b.length) {
    acc.push(path);
    return acc;
  }
  for (const k of new Set([...Object.keys(a), ...Object.keys(b)])) diffPaths(a[k], b[k], `${path}.${k}`, acc);
  return acc;
}

const pick = (v, path) => path.split(".").filter(Boolean).reduce((x, k) => (x == null ? x : x[k]), v);

function matches(rule, c) {
  const has = (want, got) => Object.entries(want).every(([k, v]) => (v === "*" ? got?.[k] !== undefined : typeof v === "object" && v !== null ? has(v, got?.[k] ?? {}) : got?.[k] === v));
  const pathsAllowed = !rule.only || (c.paths ?? []).every((p) => new RegExp(rule.only).test(p));
  return has(rule.when, c) && pathsAllowed;
}

const rows = [];
for (const c of cases) {
  const sess = old.session();
  sess.start();
  c.ops.forEach((op, i) => sess.step(op, i));
  const before = sess.project();
  const o = oldDrop(sess, c);
  sess.settle();
  const after = sess.project();
  const oldChanged = diffPaths(before, after).length > 0;
  const row = { scene: c.scene, source: c.source, target: c.target, spot: c.spot, gpui: c.reach, old: o.reach, oldWhy: o.why, oldDrop: o.drop, msgs: c.msgs, refused: c.refused };
  if (!c.reach && !o.reach) row.verdict = "both-refuse";
  else if (!c.reach) row.verdict = oldChanged ? "gpui-unreachable" : "both-noop";
  else {
    const paths = diffPaths(c.proj, after);
    const gpuiChanged = diffPaths(before, c.proj).length > 0;
    if (!paths.length) row.verdict = gpuiChanged ? "same" : "both-noop";
    else if (!o.reach || !oldChanged) row.verdict = gpuiChanged ? "old-refuses" : "same";
    else if (!gpuiChanged) row.verdict = "gpui-noop";
    else row.verdict = "differ";
    row.paths = paths;
    if (paths.length) {
      row.detail = paths.slice(0, 4).map((p) => ({ path: p, gpui: pick(c.proj, p), old: pick(after, p) }));
      const brief = (v) => ({ order: v.windows?.[0]?.order, groups: v.groups, splits: v.splits, pins: Object.fromEntries(Object.entries(v.tabs ?? {}).filter(([, t]) => t.pin).map(([k, t]) => [k, t.pin])) });
      row.states = { before: brief(before), gpui: brief(c.proj), old: brief(after) };
    }
  }
  const rule = deliberate.find((r) => matches(r, row));
  if (rule) row.deliberate = rule.reason;
  rows.push(row);
}

const histogram = {};
for (const r of rows) histogram[r.verdict] = (histogram[r.verdict] ?? 0) + 1;
const failing = rows.filter((r) => !["same", "both-noop", "both-refuse"].includes(r.verdict) && !r.deliberate);
const marked = rows.filter((r) => r.deliberate);
writeFileSync(join(out, "report.json"), JSON.stringify({ histogram, rows }, null, 1));
const line = (r) => `- ${r.scene} ${JSON.stringify(r.source)} -> ${JSON.stringify(r.target)} [${r.spot}] ${r.verdict}${r.oldWhy ? ` (${r.oldWhy})` : ""}${r.deliberate ? ` DELIBERATE: ${r.deliberate}` : ""}\n  gpui: ${(r.msgs ?? []).join(" ; ").slice(0, 300)}${r.detail ? `\n  ${JSON.stringify(r.detail).slice(0, 600)}` : ""}`;
writeFileSync(join(out, "report.md"), `# Drop differential\n\n${rows.length} cases\n\n${Object.entries(histogram).map(([k, v]) => `- ${k}: ${v}`).join("\n")}\n\n## Unmarked (${failing.length})\n\n${failing.map(line).join("\n")}\n\n## Deliberate (${marked.length})\n\n${marked.map(line).join("\n")}\n`);
console.log(`${rows.length} drop cases: ${Object.entries(histogram).map(([k, v]) => `${k} ${v}`).join(", ")}; ${marked.length} deliberate, ${failing.length} unmarked. Report: ${join(out, "report.md")}`);
process.exit(failing.length ? 1 : 0);
