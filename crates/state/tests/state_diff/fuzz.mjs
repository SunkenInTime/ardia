#!/usr/bin/env node
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, symlinkSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const HELP = `Differential state fuzzer: the old TypeScript app (the spec) against crates/state.

  node crates/state/tests/state_diff/fuzz.mjs [--runs 3000] [--len 30] [--seed 1]
       [--old <apps/browser dir>] [--main-repo ~/ardia] [--rust-bin <test binary>]
       [--tree <cargo workspace>] [--target-dir <dir>] [--out /tmp/state-diff]
       [--batch 100] [--without op,op] [--cross-window 0] [--replay <file.json> [--dump]]

--old defaults to a snapshot of the legacy desktop snapshot made with git archive from --main-repo.
--rust-bin defaults to building the state_diff test target in --tree.
--without leaves those ops out of generated sequences.
--cross-window is the share of multi-tab ops that pick tabs from any window (the UI selects inside one).
--replay prints the first mismatch of each op sequence in a JSON array of sequences.
--dump, with --replay, prints both apps' full state at the mismatch step and the step before it.
Writes report.json and report.md to --out.`;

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
const out = resolve(opt("out", "/tmp/state-diff"));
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

if (!process.env.STATE_DIFF_CHILD) {
  snapshotOldApp();
  const child = spawnSync(process.execPath, ["--no-warnings", "--import", join(oldDir, "src/test-loader.mjs"), fileURLToPath(import.meta.url), ...argv], {
    cwd: oldDir,
    stdio: "inherit",
    env: { ...process.env, STATE_DIFF_CHILD: "1", STATE_DIFF_OLD: oldDir },
  });
  process.exit(child.status ?? 1);
}

const { loadOldApp } = await import(pathToFileURL(join(here, "old_app.mjs")).href);
const table = JSON.parse(readFileSync(join(here, "ops.json"), "utf8")).ops;
const runs = Number(opt("runs", 3000));
const len = Number(opt("len", 30));
const seed = Number(opt("seed", 1));
const batchSize = Number(opt("batch", 100));
mkdirSync(out, { recursive: true });

function rustBinary() {
  const given = opt("rust-bin");
  if (given) return given;
  const targetDir = resolve(opt("target-dir", join(tree, "target/state-diff")));
  const build = spawnSync("cargo", ["test", "-p", "state", "--test", "state_diff", "--no-run", "--message-format=json"], {
    cwd: tree,
    env: { ...process.env, CARGO_TARGET_DIR: targetDir },
    encoding: "utf8",
    maxBuffer: 1 << 28,
    stdio: ["ignore", "pipe", "inherit"],
  });
  const exe = build.stdout
    .split("\n")
    .filter((l) => l.startsWith("{"))
    .map((l) => JSON.parse(l))
    .find((m) => m.reason === "compiler-artifact" && m.target?.name === "state_diff" && m.executable)?.executable;
  if (!exe) throw new Error("state_diff test binary did not build");
  return exe;
}

const old = await loadOldApp(pathToFileURL(join(oldDir, "src/")).href);
const rustBin = rustBinary();

function runRust(seqs) {
  const input = join(out, `batch-${process.pid}.json`);
  const output = join(out, `batch-${process.pid}.out.json`);
  writeFileSync(input, JSON.stringify(seqs));
  const r = spawnSync(rustBin, ["--ignored", "--exact", "replay_batch", "--test-threads", "1", "-q"], {
    env: { ...process.env, STATE_DIFF_IN: input, STATE_DIFF_OUT: output },
    encoding: "utf8",
    maxBuffer: 1 << 28,
  });
  if (r.status !== 0) {
    if (seqs.length === 1) return [[{ op: "panic", status: "panic", proj: { panic: (r.stdout + r.stderr).split("\n").filter((l) => l.includes("panicked") || l.includes("thread")).slice(0, 3).join(" | ") } }]];
    const half = Math.ceil(seqs.length / 2);
    return [...runRust(seqs.slice(0, half)), ...runRust(seqs.slice(half))];
  }
  return JSON.parse(readFileSync(output, "utf8"));
}

function mulberry(a) {
  return () => {
    a |= 0;
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const SITES = ["https://mail.test/", "https://docs.test/", "https://news.test/", "https://chat.test/"];
const crossWindow = Number(opt("cross-window", 0));
const without = new Set((opt("without", "") || "").split(",").filter(Boolean));
const weighted = Object.entries(table)
  .filter(([name]) => !without.has(name))
  .flatMap(([name, spec]) => Array(spec.weight).fill(name));

function generate(rand) {
  const sess = old.session();
  sess.start();
  const ops = [];
  const ts = [{ op: "start", status: "ok", proj: sess.project() }];
  let unique = 0;
  const pick = (list) => (list.length ? list[Math.floor(rand() * list.length)] : undefined);
  const url = () => (rand() < 0.5 ? pick(SITES) : `https://n${unique++}.test/`);
  while (ops.length < len) {
    const labels = sess.labels();
    const name = pick(weighted);
    const spec = table[name];
    const op = { op: name };
    let ok = true;
    const some = (list, lo, hi) => {
      const pool = [...list];
      const n = Math.min(pool.length, lo + Math.floor(rand() * (hi - lo + 1)));
      const chosen = [];
      while (chosen.length < n) chosen.push(pool.splice(Math.floor(rand() * pool.length), 1)[0]);
      return chosen;
    };
    for (const [arg, kind] of Object.entries(spec.args)) {
      const v = {
        window: () => pick(labels.w),
        tab: () => pick(labels.t),
        "tab?": () => (rand() < 0.35 ? null : pick(labels.t)),
        tabs: () => some(rand() < crossWindow ? labels.t : (pick(labels.byWindow) ?? []), 1, 3),
        tabs2: () => some(rand() < crossWindow ? labels.t : (pick(labels.byWindow) ?? []), 2, 3),
        group: () => pick(labels.g),
        "group?": () => pick(labels.g) ?? null,
        "parent?": () => (rand() < 0.3 ? null : (pick(labels.g) ?? null)),
        members: () => {
          const inside = labels.members[op.g] ?? [];
          const near = (labels.byWindow.find((row) => row.includes(inside[0])) ?? []).filter((x) => !inside.includes(x));
          const chosen = some(inside, 1, Math.max(1, inside.length - 1));
          if (near.length && rand() < 0.25) chosen.push(pick(near));
          return chosen;
        },
        split: () => pick(labels.s),
        profile: () => pick(labels.p),
        bool: () => rand() < 0.5,
        pin: () => pick([null, "row", "tile", "tile"]),
        lane: () => pick(["list", "list", "group", "row", "tile"]),
        folder: () => pick(["f0", "f1"]),
        number: () => (rand() < 0.2 ? "last" : 1 + Math.floor(rand() * 9)),
        rare: () => rand() < 0.1,
      }[kind]();
      if (v === undefined || (Array.isArray(v) && !v.length)) ok = false;
      op[arg] = v;
    }
    if (!ok) continue;
    if (name === "newTab") {
      if (!op.blank) op.url = url();
      delete op.blank;
    }
    if (name === "openWindow" || name === "navigate") op.url = url();
    if (name === "group" && rand() < 0.25 && labels.g.length) op.pinned = false;
    ops.push(op);
    const status = sess.step(op, ops.length - 1);
    ts.push({ op: name, status, proj: sess.project() });
  }
  return { ops, ts };
}

function diffPaths(a, b, path = "", acc = []) {
  if (a === b) return acc;
  if (path.endsWith(".entries") && (a === null || b === null)) return acc;
  if (typeof a !== "object" || typeof b !== "object" || a === null || b === null || Array.isArray(a) !== Array.isArray(b)) {
    acc.push(path);
    return acc;
  }
  if (Array.isArray(a)) {
    if (a.length !== b.length || a.some((x, i) => typeof x !== "object" && x !== b[i])) {
      if (a.every((x) => typeof x !== "object") && b.every((x) => typeof x !== "object")) {
        acc.push(path);
        return acc;
      }
    }
    for (let i = 0; i < Math.max(a.length, b.length); i++) diffPaths(a[i], b[i], `${path}.${i}`, acc);
    return acc;
  }
  for (const k of new Set([...Object.keys(a), ...Object.keys(b)])) diffPaths(a[k], b[k], `${path}.${k}`, acc);
  return acc;
}

const general = (path) =>
  path
    .replace(/^\./, "")
    .replace(/^windows\.\d+/, "windows.*")
    .replace(/^(tabs|groups|splits)\.[tgs]\d+/, "$1.*")
    .replace(/^profiles\.\d+/, "profiles.*")
    .replace(/\.numbered\.\d+/, ".numbered")
    .replace(/\.order\.p\d+.*/, ".order")
    .replace(/\.(order|view|tabs|panes|tiles|pinned|list)\.\d+.*/, ".$1")
    .replace(/\.actives\..*/, ".actives");

function firstMismatch(ts, rs) {
  for (let i = 0; i < Math.max(ts.length, rs.length); i++) {
    const a = ts[i];
    const b = rs[i];
    if (!a || !b) return { step: i, paths: ["steps"], signature: "length" };
    if (b.op === "panic") return { step: i, paths: ["panic"], signature: `panic|${b.proj.panic}` };
    const paths = diffPaths(a.proj, b.proj);
    if (paths.length) {
      const kinds = [...new Set(paths.map(general))].sort();
      const field = kinds.find((k) => !k.startsWith("windows.*.close") && !k.startsWith("windows.*.numbered") && !k.startsWith("windows.*.next") && !k.startsWith("windows.*.prev")) ?? kinds[0];
      return { step: i, paths, signature: `${a.op}|${field}` };
    }
  }
  return null;
}

const runOld = (ops) => old.run(ops);

function check(seqs) {
  const rust = runRust(seqs);
  return seqs.map((ops, i) => firstMismatch(runOld(ops), rust[i]));
}

function shrink(ops, signature) {
  let best = ops;
  let changed = true;
  let rounds = 0;
  while (changed && rounds++ < 40) {
    changed = false;
    const candidates = [];
    for (let size = Math.max(1, Math.floor(best.length / 2)); size >= 1; size = Math.floor(size / 2)) {
      for (let at = 0; at + size <= best.length; at += size) candidates.push([...best.slice(0, at), ...best.slice(at + size)]);
      if (size === 1) break;
    }
    for (let i = 0; i < candidates.length; i += 64) {
      const chunk = candidates.slice(i, i + 64);
      const results = check(chunk);
      const hit = results.findIndex((m) => m && m.signature === signature);
      if (hit >= 0) {
        const m = results[hit];
        best = chunk[hit].slice(0, m.step);
        changed = true;
        break;
      }
    }
  }
  return best;
}

function pathValue(proj, path) {
  return path
    .replace(/^\./, "")
    .split(".")
    .reduce((v, k) => (v == null ? v : v[k]), proj);
}

function explain(ops) {
  const ts = runOld(ops);
  const rs = runRust([ops])[0];
  const m = firstMismatch(ts, rs);
  if (!m) return null;
  const rows = m.paths.slice(0, 12).map((p) => ({ path: p.replace(/^\./, ""), old: pathValue(ts[m.step]?.proj, p), rust: pathValue(rs[m.step]?.proj, p) }));
  return { step: m.step, signature: m.signature, rows, oldStatus: ts.map((s) => s.status), rustStatus: rs.map((s) => s.status) };
}

const replayFile = opt("replay");
if (replayFile) {
  const seqs = JSON.parse(readFileSync(replayFile, "utf8"));
  for (const ops of seqs) {
    if (!argv.includes("--dump")) {
      console.log(JSON.stringify({ ops, mismatch: explain(ops) }, null, 1));
      continue;
    }
    const ts = runOld(ops);
    const rs = runRust([ops])[0];
    const m = firstMismatch(ts, rs);
    const at = m ? m.step : ts.length - 1;
    const strip = (p) => p && { ...p, windows: p.windows.map(({ entries, ...w }) => w) };
    for (let i = Math.max(0, at - 1); i <= at; i++) {
      console.log(`step ${i} ${ts[i]?.op}: old ${ts[i]?.status}, rust ${rs[i]?.status}`);
      console.log(`old  ${JSON.stringify(strip(ts[i]?.proj))}`);
      console.log(`rust ${JSON.stringify(strip(rs[i]?.proj))}`);
    }
    console.log(`differs at ${JSON.stringify(m?.paths ?? [])}`);
  }
  process.exit(0);
}

const rand = mulberry(seed);
const found = new Map();
let done = 0;
let mismatched = 0;
const started = performance.now();
while (done < runs) {
  const n = Math.min(batchSize, runs - done);
  const gens = Array.from({ length: n }, () => generate(rand));
  const rust = runRust(gens.map((g) => g.ops));
  gens.forEach((g, i) => {
    const m = firstMismatch(g.ts, rust[i]);
    if (!m) return;
    mismatched++;
    const ops = g.ops.slice(0, m.step);
    const seen = found.get(m.signature);
    if (!seen) found.set(m.signature, { count: 1, ops });
    else {
      seen.count++;
      if (ops.length < seen.ops.length) seen.ops = ops;
    }
  });
  done += n;
  process.stderr.write(`\r${done}/${runs} sequences, ${mismatched} mismatched, ${found.size} signatures, ${Math.round((performance.now() - started) / 1000)}s`);
}
process.stderr.write("\n");

const report = [];
for (const [signature, { count, ops }] of [...found].sort((a, b) => b[1].count - a[1].count)) {
  const minimal = shrink(ops, signature);
  report.push({ signature, count, minimal, detail: explain(minimal) });
}
const summary = { runs, len, seed, mismatchedSequences: mismatched, seconds: Math.round((performance.now() - started) / 1000), signatures: report.length };
writeFileSync(join(out, "report.json"), JSON.stringify({ summary, report }, null, 1));
const md = [
  `# State diff: ${runs} sequences of ${len} ops (seed ${seed}), ${mismatched} mismatched, ${report.length} signatures`,
  ...report.map((r) =>
    [
      `\n## ${r.signature} (${r.count} sequences)`,
      "```json",
      JSON.stringify(r.minimal),
      "```",
      ...(r.detail?.rows ?? []).map((row) => `- \`${row.path}\`: old ${JSON.stringify(row.old)} / rust ${JSON.stringify(row.rust)}`),
    ].join("\n"),
  ),
].join("\n");
writeFileSync(join(out, "report.md"), md);
console.log(md.split("\n")[0]);
console.log(`report: ${join(out, "report.md")}`);
