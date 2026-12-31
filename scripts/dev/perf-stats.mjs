import { compareVersions } from "../../apps/site/src/data/versions.ts";
import { declaredFields, knownCause, knownWait } from "./stats/known-names.mjs";
import { EVENTS, NEW_SIGNAL_HOURS, causesQuery, metricsQuery, newSignalsQuery, versionsQuery } from "./stats/perf-queries.mjs";
import { parseSince } from "./stats/since.mjs";
import { clickhouse } from "./telemetry-env.mjs";

export const MIN_INSTALLS = 50;
const RELEASED_INSTALLS = 5;
export const WORSE_BY = 0.15;
const STABLES = 3;
const NIGHTLIES = 2;
const DAYS = 7;
const NEW_SIGNAL_ROWS = 30;
const SYSTEMS = ["macOS", "Windows", "Linux"];

const METRICS = {
  stalls: ["Stalls per hour", "", 2],
  longest_stall: ["Longest stall in an hour", " ms", 50],
  missed_120: ["Missed refreshes at 120 Hz", "%", 0.5],
  missed_60: ["Missed refreshes at 60 Hz", "%", 0.5],
  dropped: ["Dropped frames", "%", 0.5],
  input_to_frame: ["Input to frame", " ms", 2],
  total_mb: ["Total memory", " MB", 50],
  browser_mb: ["Main process memory", " MB", 20],
  gpu_mb: ["GPU process memory", " MB", 20],
  renderers: ["Renderer processes", "", 2],
  browser_cpu: ["Main process CPU", "%", 0.5],
  wakeups: ["Main process wakeups", "/s", 5],
  launch_usable: ["Launch to usable", " ms", 50],
  navigation: ["Navigation to first paint", " ms", 50],
  tab_switch: ["Tab switch", " ms", 10],
  session_save: ["session.save", " ms", 2],
  engine_reply: ["engine.reply", " ms", 2],
};
const GROWS_WORSE = /_(?:ms|mb|pct|per_s)$/;

const nightly = (version) => version.includes("-nightly.");
const newestFirst = (a, b) => compareVersions(b, a);

export function pickVersions(rows) {
  const active = rows.map(([version, installs]) => [version, Number(installs)]).filter(([, installs]) => installs >= MIN_INSTALLS);
  const stables = active.filter(([v]) => !nightly(v)).sort((a, b) => b[1] - a[1]).slice(0, STABLES);
  const nightlies = active.filter(([v]) => nightly(v)).sort((a, b) => newestFirst(a[0], b[0])).slice(0, NIGHTLIES);
  return [...nightlies, ...stables].map(([v]) => v).sort(newestFirst);
}

const newerWithFew = (rows, versions) => rows.map(([version, installs]) => [version, Number(installs)])
  .filter(([v, installs]) => nightly(v) && installs >= RELEASED_INSTALLS && installs < MIN_INSTALLS && versions.filter(nightly).every((picked) => compareVersions(v, picked) > 0))
  .sort((a, b) => newestFirst(a[0], b[0])).slice(0, NIGHTLIES);

const onKnownSystem = ({ os }) => SYSTEMS.includes(os);
const number = (value) => (value === null || value === undefined ? null : Number(value));
export const toRow = ([version, os, metric, installs, p50, p95, p99, rate]) =>
  ({ version, os, metric, installs: Number(installs), p50: number(p50), p95: number(p95), p99: number(p99), rate: number(rate) });

function comparisons(rows, versions = [...new Set(rows.map((r) => r.version))]) {
  const at = new Map(rows.map((r) => [`${r.version}|${r.os}|${r.metric}`, r]));
  const ordered = versions.toSorted(newestFirst);
  return rows.flatMap((now) => {
    const { os, metric, version } = now;
    const previous = ordered.find((v) => nightly(v) === nightly(version) && compareVersions(v, version) < 0);
    const before = at.get(`${previous}|${os}|${metric}`);
    if (!before || (!METRICS[metric] && !GROWS_WORSE.test(metric))) return [];
    if (Math.min(now.installs, before.installs) < MIN_INSTALLS || now.p95 === null || before.p95 === null) return [];
    return [{ os, metric, version, previous, from: before.p95, to: now.p95, installs: [now.installs, before.installs] }];
  });
}

const worse = ({ metric, from, to }) => to - from > from * WORSE_BY && to - from >= (METRICS[metric]?.[2] ?? 0);
export function regressions(rows, versions) {
  const size = (r) => (r.from ? r.to / r.from : Infinity);
  return comparisons(rows, versions).filter(worse).sort((a, b) => newestFirst(a.version, b.version) || size(b) - size(a));
}

const show = (value) => (value === null || value === undefined ? "–" : value.toLocaleString("en-US", { maximumFractionDigits: Math.abs(value) < 10 ? 1 : 0 }));
const spread = (r) => (r && r.p95 !== null ? `${show(r.p50)} / ${show(r.p95)} / ${show(r.p99)}` : "–");
const pooled = (r) => (r && r.rate !== null ? `${show(r.rate)}, p95 ${show(r.p95)}` : "–");
const table = (head, rows) => [`| ${head.join(" | ")} |`, `|${head.map(() => "---").join("|")}|`, ...rows.map((r) => `| ${r.join(" | ")} |`)];
const label = (metric) => METRICS[metric]?.[0] ?? metric;

const SECTIONS = [
  ["Hangs", "a stall is 250 ms or more on the main thread; longest stall is p50 / p95 / p99 over hours, in ms", [
    ["Stalls per hour", "stalls", pooled], ["Longest stall in an hour", "longest_stall", spread], ["Top freeze causes", "causes"]]],
  ["Frames", "main window; share of refreshes missed, then the p95 hour; dropped also counts a 30 Hz animation as drops, so trust missed first; input to frame is p50 / p95 / p99 in ms", [
    ["Missed % at 120 Hz", "missed_120", pooled], ["Missed % at 60 Hz", "missed_60", pooled], ["Dropped %", "dropped", pooled], ["Input to frame", "input_to_frame", spread]]],
  ["Memory and CPU", "p50 / p95 / p99, memory in MB; CPU and wakeups are the main process", [
    ["Total", "total_mb", spread], ["Main process", "browser_mb", spread], ["GPU process", "gpu_mb", spread],
    ["Renderers", "renderers", spread], ["CPU %", "browser_cpu", spread], ["Wakeups/s", "wakeups", spread]]],
  ["Speed", "p50 / p95 / p99 in ms; navigation and tab switch have no p99 of their own, so theirs is taken over p95s; tab switch ends at Ardia's own frame, before any page load", [
    ["Launch to usable", "launch_usable", spread], ["Navigation to first paint", "navigation", spread], ["Tab switch", "tab_switch", spread],
    ["session.save", "session_save", spread], ["engine.reply", "engine_reply", spread]]],
];

export function formatReport({ since, now, versions, rows, causes, signals, undeclared, tooFew, problems }) {
  const byCell = new Map(rows.map((r) => [`${r.version}|${r.os}|${r.metric}`, r]));
  const cell = (version, os, metric) => byCell.get(`${version}|${os}|${metric}`);
  const out = [`**Ardia performance, ${new Date(since).toISOString().slice(0, 16)} to ${new Date(now).toISOString().slice(0, 16)} UTC** (copies that share usage; – means not sent)`];
  const all = [...rows, ...signals];
  const flags = regressions(all, versions);
  const partial = problems.some((p) => !p.startsWith("freeze causes"));
  out.push("", `**Worse than the version before** (p95 up more than ${WORSE_BY * 100}%, ${MIN_INSTALLS}+ installs each, same channel)`);
  if (!flags.length) out.push(!comparisons(all, versions).length ? "- No data to compare" : partial ? "- None in what could be fetched" : "- None");
  for (const f of flags) {
    const unit = METRICS[f.metric]?.[1] ?? "";
    const rise = f.from ? `+${show((100 * (f.to - f.from)) / f.from)}%` : "from zero";
    out.push(`- **${f.version}** ${f.os}: ${label(f.metric)} ${show(f.from)} → ${show(f.to)}${unit} (${rise} on ${f.previous}; ${show(f.installs[0])} and ${show(f.installs[1])} installs)`);
  }
  if (flags.length && partial) out.push("- Some numbers couldn't be fetched, so more may be worse");
  if (tooFew.length) out.push("", `Too new to compare, under ${MIN_INSTALLS} installs: ${tooFew.map(([v, installs]) => `${v} (${installs})`).join(", ")}`);
  if (flags.length) out.push("", "A flag is a lead to check, not proof: people on a new version can differ in tabs, hardware and time since launch.");
  const places = SYSTEMS.flatMap((os) => versions.map((version) => [version, os])).filter(([version, os]) => [...rows, ...causes].some((r) => r.version === version && r.os === os));
  for (const [title, note, columns] of SECTIONS) {
    const body = places.flatMap(([version, os]) => {
      const cells = columns.flatMap(([, metric]) => cell(version, os, metric) ?? []);
      const top = causes.filter((c) => c.version === version && c.os === os).map((c) => `${c.cause}${c.waiting ? ` (${c.waiting})` : ""} ${c.share}%`);
      if (!cells.length && !(top.length && columns.some(([, metric]) => metric === "causes"))) return [];
      const installs = cells.length ? Math.max(...cells.map((r) => r.installs)) : null;
      return [[os, version, `${show(installs)}${cells.length && installs < MIN_INSTALLS ? " (few)" : ""}`,
        ...columns.map(([, metric, format]) => (metric === "causes" ? top.join(", ") || "–" : format(cell(version, os, metric))))]];
    });
    out.push("", `**${title}** (${note})`, "", ...table(["System", "Version", "Installs", ...columns.map(([name]) => name)], body));
  }
  out.push("", `**New resource, hang and frame-pacing fields** (last ${NEW_SIGNAL_HOURS} h, found by name)`);
  if (signals.length) {
    const shown = signals.toSorted((a, b) => b.installs - a.installs).slice(0, NEW_SIGNAL_ROWS);
    out.push("", ...table(["Field", "System", "Version", "Installs", "p50 / p95 / p99"],
      shown.map((r) => [r.metric, r.os, r.version, show(r.installs), r.p95 === null ? "text" : spread(r)])));
    if (signals.length > shown.length) out.push("", `${signals.length - shown.length} more rows in --json`);
  } else if (!undeclared && !problems.some((p) => p.startsWith("new fields"))) out.push("- None sent yet. They appear here once a version sends them.");
  if (undeclared) out.push("", `Fields left out because \`crates/telemetry/schema.toml\` doesn't declare them here: ${undeclared}`);
  if (problems.length) out.push("", `**Couldn't fetch:** ${problems.join("; ")}`);
  return out.join("\n");
}

export async function perfReport({ since: from, json = false, now = Date.now(), query = clickhouse, declared = declaredFields() }) {
  const since = from ? parseSince(from, now) : now - DAYS * 864e5;
  const sinceSec = Math.floor(since / 1000);
  const active = await query(versionsQuery(sinceSec));
  const versions = pickVersions(active);
  const problems = [];
  const read = async (name, sql) => {
    try {
      return await query(sql);
    } catch (error) {
      problems.push(`${name}: ${String(error.message ?? error).split("\n")[0].slice(0, 200)}`);
      return [];
    }
  };
  const recent = Math.max(sinceSec, Math.floor(now / 1000) - NEW_SIGNAL_HOURS * 3600);
  const [causes, signals, ...metrics] = !versions.length ? [[], []] : await Promise.all([
    read("freeze causes", causesQuery(sinceSec, versions)),
    read("new fields", newSignalsQuery(recent, versions)),
    ...Object.keys(EVENTS).map((event) => read(event, metricsQuery(event, sinceSec, versions))),
  ]);
  const isDeclared = ({ metric }) => {
    const [event, field, ...rest] = metric.split(".");
    return !rest.length && Boolean(declared.get(event)?.has(field));
  };
  const found = signals.map(toRow).filter(onKnownSystem);
  const data = {
    since, now, versions, problems, tooFew: newerWithFew(active, versions),
    rows: metrics.flat().map(toRow).filter(onKnownSystem),
    signals: found.filter(isDeclared),
    undeclared: new Set(found.filter((r) => !isDeclared(r)).map((r) => r.metric)).size,
    causes: causes.map(([version, os, cause, waiting, freezes, share]) => ({ version, os, cause: knownCause(cause), waiting: knownWait(waiting), freezes: Number(freezes), share: Number(share) })).filter(onKnownSystem),
  };
  return json ? JSON.stringify({ ...data, regressions: regressions([...data.rows, ...data.signals], versions) }) : formatReport(data);
}
