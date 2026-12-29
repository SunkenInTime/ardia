#!/usr/bin/env node
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, realpathSync } from "node:fs";
import { posix } from "node:path";
import { parseArgs } from "node:util";
import { frameKey, freezeFrames, imageUuids, nativeFrames } from "../dev/symbols/frames.mjs";
import { demangle } from "../dev/symbols/symbol-map.mjs";

const usage = `node scripts/perf/telemetry-hotspots.mjs [<telemetry.jsonl>...] [--version VERSION] [--since HOURS]
    [--sample FILE]... [--dsym PATH]... [--top N] [--json]

Ranks FPS drops, freezes, profile switches and launches from telemetry logs, and the main thread's hotspots from
macOS sample files, as Markdown for a GitHub issue. Logs are in Telemetry/local of Ardia's data folder.

  --version VERSION  only events from this app version (request lines move between versions)
  --since HOURS      only events from the last HOURS hours
  --sample FILE      output of the macOS sample command, repeatable
  --dsym PATH        a .dSYM or its DWARF file, repeatable; names frames with atos on a Mac; refused if from another build
  --top N            rows per table, 10 by default
  --json             print the numbers as JSON instead`;

const IMAGE_LINE = /^\s*0x([0-9a-f]+) -\s+\S+\s+(\+?).*? <([0-9A-Fa-f-]{36})> (\/.+)$/gm;
const LEGACY = { LT: "<", GT: ">", RF: "&", BP: "*", LP: "(", RP: ")", C: ",", SP: "@" };
const UNNAMED = /^(?:0x[0-9a-f]+|\?\?\?)/;
const EVENTS = new Set(["app_fps_drop", "app_freeze", "profile_switched", "perf_launch"]);

const word = (value) => (typeof value === "string" && /^[a-z0-9_]{1,40}$/.test(value) ? value : "unknown");
const numbers = (values) => values.filter(Number.isFinite).sort((a, b) => a - b);
const hex = (value) => `0x${value.toString(16)}`;

export function percentile(values, share) {
  const sorted = numbers(values);
  return sorted.length ? sorted[Math.max(0, Math.ceil(share * sorted.length) - 1)] : null;
}

const spread = (values) => ({ count: numbers(values).length, p50: percentile(values, 0.5), p95: percentile(values, 0.95) });

function withoutGenerics(text) {
  let [depth, impl, out] = [0, false, ""];
  for (let i = 0; i < text.length; i++) {
    if (!depth && !impl && text.startsWith("<impl ", i)) [impl, out] = [true, `${out}{`];
    else if (!depth && impl && text[i] === ">" && text[i - 1] !== "-") [impl, out] = [false, `${out}}`];
    else if (text[i] === "<") depth++;
    else if (text[i] === ">" && text[i - 1] !== "-") depth--;
    else if (!depth) out += text[i];
    if (depth < 0) return text;
  }
  return depth ? text : out.replace(/(?:::){2,}/g, "::").replace(/::$/, "");
}

function implementor(name) {
  let [depth, as] = [0, -1];
  for (let i = 0; i < name.length; i++) {
    if (name[i] === "<") depth++;
    else if (name[i] === ">" && name[i - 1] !== "-" && --depth === 0) return { inner: name.slice(1, i), as: as - 1, tail: name.slice(i + 1) };
    else if (depth === 1 && name.startsWith(" as ", i)) as = i;
  }
  return null;
}

export function shortName(symbol) {
  if (/^[-+]\[/.test(symbol) || /\boperator[^\w:]/.test(symbol)) return symbol;
  const name = symbol
    .replace(/::h[0-9a-f]{16}$/, "")
    .replace(/\$(LT|GT|RF|BP|LP|RP|C|SP)\$/g, (_, code) => LEGACY[code])
    .replace(/\$u([0-9a-f]{2,4})\$/g, (_, code) => String.fromCharCode(parseInt(code, 16)))
    .replace(/(?<=\w)\.\.(?=[\w<{])/g, "::")
    .replace(/(^|::)_</g, "$1<")
    .replace(/\[[0-9a-f]{8,16}\]/g, "")
    .replace(/\{\{([^{}]+)\}\}/g, "{$1}")
    .replace(/\{closure#\d+\}/g, "{closure}")
    .replaceAll("(anonymous namespace)", "{anonymous}");
  const found = name.startsWith("<") ? implementor(name) : null;
  if (!found) return withoutGenerics(name).replace(/\(.*$/, "").trim() || symbol;
  const tail = withoutGenerics(found.tail);
  if (found.as < 0) return withoutGenerics(found.inner) + tail;
  const trait = withoutGenerics(found.inner.slice(found.as + 4)).split("::").at(-1);
  return `<${shortName(found.inner.slice(0, found.as))} as ${trait}>${tail}`;
}

export function readEvents(texts, { version, since, now = Date.now() } = {}) {
  const events = [];
  const seen = new Set();
  let unreadable = 0;
  for (const line of texts.flatMap((text) => text.split("\n")).filter((text) => text.trim())) {
    let row;
    try { row = JSON.parse(line); } catch { unreadable++; }
    const props = row?.properties;
    if (!EVENTS.has(row?.event) || !props || typeof props !== "object") continue;
    if ((version && props.$app_version !== version) || (since && !(row.at >= now - since * 3600000)) || (row.uuid && seen.has(row.uuid))) continue;
    seen.add(row.uuid);
    events.push({ event: row.event, props });
  }
  return { events, unreadable };
}

const versionsOf = (rows) => [...new Set(rows.map((props) => props.$app_version ?? "").filter((version) => /^[\w.+-]{1,40}$/.test(version)))].sort();

function dropClusters(rows) {
  const valid = rows.filter(({ fps, target_hz }) => fps > 0 && target_hz > 0);
  const site = (props) => [word(props.activity), word(props.component), Number.isSafeInteger(props.request_line) ? props.request_line : null];
  return [...Map.groupBy(valid, (props) => JSON.stringify(site(props))).values()].map((drops) => {
    const [activity, component, request_line] = site(drops[0]);
    const [cpu, wait] = ["work_us", "pre_draw_wait_us"].map((field) => drops.filter((props) => props[field] > 1000000 / props.target_hz).length);
    const bound = [cpu * 2 >= drops.length && "CPU", wait * 2 >= drops.length && "wait"].filter(Boolean).join(" + ") || "neither";
    const field = (name) => ({ min: percentile(drops.map((props) => props[name]), 0), ...spread(drops.map((props) => props[name])) });
    return {
      activity, component, request_line, count: drops.length, bound, cpu_over_budget: cpu, wait_over_budget: wait, versions: versionsOf(drops),
      fps: field("fps"), work_us: field("work_us"), pre_draw_wait_us: field("pre_draw_wait_us"), missed_refreshes: field("missed_refreshes"),
    };
  }).sort((a, b) => b.count - a.count || b.work_us.p95 - a.work_us.p95);
}

function launchMarks(rows) {
  const marks = new Set(rows.flatMap((props) => Object.keys(props).filter((key) => /^[a-z0-9_]{1,40}_ms$/.test(key) && Number.isFinite(props[key]))));
  const of = (mark, cold) => spread(rows.filter((props) => props.cold === cold).map((props) => props[mark]));
  return [...marks].map((mark) => ({ mark, all: spread(rows.map((props) => props[mark])), cold: of(mark, true), warm: of(mark, false) })).sort((a, b) => a.all.p50 - b.all.p50);
}

export function parseSample(text, index = 0) {
  const images = new Map();
  for (const [, base, own, uuid, path] of text.matchAll(IMAGE_LINE)) {
    images.set(posix.basename(path.trim()), { base: parseInt(base, 16), own: own === "+", uuid: uuid.toLowerCase() });
  }
  const graph = text.split(/^Call graph:\s*$/m)[1]?.split(/^Total number in stack/m)[0] ?? "";
  const [frames, open] = [[], []];
  let [total, main] = [0, false];
  for (const line of graph.split("\n")) {
    const thread = line.match(/^\s+(\d+) Thread_(.*)$/);
    if (thread) {
      main = thread[2].includes("com.apple.main-thread");
      if (main) total += Number(thread[1]);
      open.length = 0;
      continue;
    }
    const [, indent, samples, body] = (main && line.match(/^([ +|:!]*)(\d+) (.+)$/)) || [];
    if (!body) continue;
    while (open.length && open.at(-1).depth >= indent.length) open.pop();
    const [parent, count] = [open.at(-1), Number(samples)];
    const [, name, image = ""] = body.match(/^(.*?) {2}\(in ([^)]+)\)/) ?? [null, body.split("  ")[0]];
    const address = parseInt(body.match(/\[0x([0-9a-f]+)/)?.[1], 16);
    const at = images.get(image);
    const frame = { sample: index + 1, address, depth: indent.length, parent, count, self: count, name, image, own: at?.own ?? !images.size, place: body.match(/ {2}([\w.+-]+:\d+)\s*$/)?.[1] };
    if (at && address >= at.base) Object.assign(frame, { uuid: at.uuid, offset: address - at.base });
    if (parent) Object.assign(parent, { self: parent.self - count, returns: true });
    for (const list of [frames, open]) list.push(frame);
  }
  if (!total) throw new Error("a sample file has no main thread in its call graph");
  return { total, frames };
}

const lookupOffset = (frame) => (frame.returns ? frame.offset - 1 : frame.offset);

export function symbolicate(frames, dsyms, run) {
  const [names, unused] = [new Map(), []];
  for (const dsym of dsyms) {
    let [matched, otherBuild] = [false, false];
    for (const [, id, arch, file] of run("dwarfdump", ["--uuid", dsym]).matchAll(/^UUID: ([0-9A-Fa-f-]{36}) \(([^)]+)\) (.+)$/gm)) {
      const uuid = id.toLowerCase();
      const offsets = [...new Set(frames.filter((frame) => frame.uuid === uuid).map(lookupOffset))];
      matched ||= offsets.length > 0;
      otherBuild ||= frames.some((frame) => frame.image === posix.basename(file) && frame.uuid && frame.uuid !== uuid);
      for (let from = 0; from < offsets.length; from += 4000) {
        const chunk = offsets.slice(from, from + 4000);
        const lines = run("atos", ["-arch", arch, "-o", file, "-offset", ...chunk.map(hex)]).split("\n");
        chunk.forEach((offset, i) => {
          const [, name, place] = lines[i]?.match(/^(.+?) \(in [^)]+\)(?: \(([^()]+:\d+)\))?/) ?? [];
          if (name && !UNNAMED.test(name)) names.set(frameKey(uuid, offset), { name, place });
        });
      }
    }
    if (!matched && otherBuild) throw new Error(`${posix.basename(dsym)} is from another build: no recorded stack has its UUID`);
    if (!matched) unused.push(posix.basename(dsym));
  }
  return { names, unused };
}

function nameFrames(frames, names, demangler) {
  for (const frame of frames) {
    const found = frame.uuid && names.get(frameKey(frame.uuid, lookupOffset(frame)));
    if (found) Object.assign(frame, found);
    else frame.raw = !frame.name || UNNAMED.test(frame.name);
  }
  const unique = [...new Set(frames.flatMap((frame) => (frame.raw ? [] : frame.name)))];
  const demangled = new Map(demangler(unique).map((name, i) => [unique[i], name]));
  for (const frame of frames) {
    const place = frame.uuid ? `${frame.image} + ${hex(frame.offset)}` : `${frame.image || "unknown image"} at ${frame.address ? hex(frame.address) : "an unknown address"}`;
    frame.full = frame.raw ? `${place} (${frame.uuid ? `build ${frame.uuid}` : `sample file ${frame.sample}`})` : demangled.get(frame.name);
    frame.name = frame.raw ? place : shortName(frame.full);
    frame.key = `${frame.image}\n${frame.full}`;
  }
  for (const same of Map.groupBy(frames, (frame) => frame.name).values()) {
    if (same.some((frame) => frame.full !== same[0].full)) for (const frame of same) frame.name = frame.full;
  }
}

function sampleHotspots(samples, top) {
  const total = samples.reduce((sum, sample) => sum + sample.total, 0);
  const functions = new Map();
  for (const frame of samples.flatMap((sample) => sample.frames)) {
    const entry = functions.get(frame.key) ?? { name: frame.name, image: frame.image, own: frame.own, inclusive: 0, self: 0, places: new Map() };
    functions.set(frame.key, entry);
    let caller = frame.parent;
    while (caller && caller.key !== frame.key) caller = caller.parent;
    if (!caller) entry.inclusive += frame.count;
    entry.self += Math.max(0, frame.self);
    if (frame.place) entry.places.set(frame.place, (entry.places.get(frame.place) ?? 0) + frame.count);
  }
  const rows = [...functions.values()].map(({ places, ...entry }) => ({
    ...entry, inclusive_pct: (100 * entry.inclusive) / total, self_pct: (100 * entry.self) / total,
    place: [...places].sort((a, b) => b[1] - a[1])[0]?.[0] ?? null,
  }));
  const ranked = (field, keep) => rows.filter((row) => row[field] > 0 && keep(row)).sort((a, b) => b[field] - a[field]).slice(0, top);
  return { files: samples.length, samples: total, frames_without_image: samples.flatMap((sample) => sample.frames).filter((frame) => !frame.uuid).length, inclusive: ranked("inclusive", (row) => row.own), self: ranked("self", () => true) };
}

function freezeClusters(freezes) {
  const system = ({ props }) => `system code (${word(props.cause)})`;
  return [...Map.groupBy(freezes, (row) => row.frame?.key ?? system(row)).values()].map((rows) => ({
    name: rows[0].frame?.name ?? system(rows[0]), place: rows.find(({ frame }) => frame?.place)?.frame.place ?? null, count: rows.length, ongoing: rows.filter(({ props }) => props.freeze_ongoing === true).length,
    freeze_ms: spread(rows.map(({ props }) => props.freeze_ms)), max_ms: percentile(rows.map(({ props }) => props.freeze_ms), 1),
    causes: [...new Set(rows.map(({ props }) => word(props.cause)))].sort(), waits: [...new Set(rows.map(({ props }) => word(props.wait)))].sort(),
  })).sort((a, b) => b.count - a.count || b.max_ms - a.max_ms);
}

export function analyze({ logs = [], samples = [], dsyms = [], version, since, now, top = 10 }, {
  run = (command, args) => execFileSync(command, args, { encoding: "utf8", maxBuffer: 1 << 28 }), demangler = (names) => demangle(names, undefined, (name) => name),
} = {}) {
  const { events, unreadable } = readEvents(logs, { version, since, now });
  const of = (event) => events.filter((row) => row.event === event).map((row) => row.props);
  const [switches, launches] = [of("profile_switched"), of("perf_launch")];
  const parsed = samples.map(parseSample);
  const freezes = of("app_freeze").map((props) => {
    const stacks = [props.freeze_frames, props.freeze_late_frames ?? props.freeze_frames].map((stack) => nativeFrames(freezeFrames(stack), imageUuids(props.freeze_images)));
    return { props, frames: stacks.flat(), frame: stacks[1].at(-1) };
  });
  const frames = [...parsed, ...freezes].flatMap((stack) => stack.frames);
  const { names, unused } = symbolicate(frames, dsyms, run);
  nameFrames(frames, names, demangler);
  return {
    scope: { events: events.length, unreadable_lines: unreadable, version: version ?? null, since_hours: since ?? null, unused_dsyms: unused, versions: versionsOf(events.map((row) => row.props)) },
    fps_drops: dropClusters(of("app_fps_drop")).slice(0, top),
    freezes: freezeClusters(freezes).slice(0, top),
    profile_switches: [["all", switches], ...Map.groupBy(switches, (props) => word(props.via))].filter(([, rows]) => rows.length).map(([via, rows]) => ({ via, ...spread(rows.map((props) => props.switch_ms)) })),
    launches: { count: launches.length, unknown: launches.filter((props) => typeof props.cold !== "boolean").length, marks: launchMarks(launches) },
    sample: parsed.length ? sampleHotspots(parsed, top) : null,
  };
}

const code = (text) => `\`${text.replaceAll("`", "'").replaceAll("|", "\\|")}\``;
const shown = (value, scale = 1, digits = 0) => (value === null ? "–" : (value / scale).toFixed(digits));
const table = (title, head, rows) => (rows.length ? [`### ${title}`, "", `| ${head.join(" | ")} |`, `|${head.map(() => " --- |").join("")}`, ...rows.map((row) => `| ${row.join(" | ")} |`), ""] : []);

export function markdown({ scope, fps_drops, freezes, profile_switches, launches, sample }) {
  const two = ({ p50, p95 }, scale, digits) => `${shown(p50, scale, digits)} / ${shown(p95, scale, digits)}`;
  const three = (field, scale, digits) => `${shown(field.min, scale, digits)} / ${two(field, scale, digits)}`;
  const functions = (title, field) => table(`Main thread, ${title} (${sample?.samples} samples)`, ["#", "Function", "Source", "Image", "Samples", "Share"], (sample?.[field] ?? []).map((row, i) => [
    i + 1, code(row.name), row.place ? code(row.place) : "–", row.image || "–", row[field], `${row[`${field}_pct`].toFixed(1)}%`,
  ]));
  const window = scope.since_hours ? `, last ${scope.since_hours} h` : "";
  const lines = [
    "## Performance hotspots", "",
    `${scope.events} telemetry events${window}, versions: ${scope.versions.join(", ") || "none"}.${scope.unreadable_lines ? ` ${scope.unreadable_lines} unreadable lines skipped.` : ""}${scope.unused_dsyms.map((name) => ` ${name} wasn't used: no recorded stack runs through its image.`).join("")}${sample?.frames_without_image ? ` Sampled frames without an entry under Binary Images: ${sample.frames_without_image}. App and system functions may be mixed up.` : ""}`, "",
    ...table("FPS drops (min / median / p95)", ["#", "Activity", "Requested by", "Drops", "Bound by", "FPS", "Work ms", "Wait before draw ms", "Missed refreshes", "Versions"], fps_drops.map((row, i) => [
      i + 1, row.activity, `${row.component}${row.request_line ? ` line ${row.request_line}` : ""}`, row.count, `${row.bound} (${row.cpu_over_budget} CPU, ${row.wait_over_budget} wait)`,
      three(row.fps, 1, 1), three(row.work_us, 1000, 1), three(row.pre_draw_wait_us, 1000, 1), three(row.missed_refreshes), row.versions.join(", ") || "–",
    ])),
    ...(fps_drops.length ? ["CPU: at least half the drops had more work than one refresh allows. Wait: at least half waited longer than that before drawing.", ""] : []),
    ...table("Freezes by innermost Ardia or Chromium frame", ["#", "Function", "Source", "Reports", "Still frozen when sent", "Median / p95 ms", "Max ms", "Cause", "Wait"], freezes.map((row, i) => [
      i + 1, code(row.name), row.place ? code(row.place) : "–", row.count, row.ongoing, two(row.freeze_ms), shown(row.max_ms), row.causes.join(", "), row.waits.join(", "),
    ])),
    ...table("Profile switches", ["Started from", "Switches", "Median / p95 ms"], profile_switches.map((row) => [row.via, row.count, two(row)])),
    ...table(`Launches (${launches.count}, ${launches.unknown} not known to be cold or warm, median / p95 ms)`, ["Mark", "All", "Cold", "Warm"], launches.marks.map((row) => [row.mark, two(row.all), two(row.cold), two(row.warm)])),
    ...functions("time inside each app function and what it calls", "inclusive"),
    ...functions("time in the function itself", "self"),
  ];
  return `${lines.join("\n").trimEnd()}\n`;
}

function main() {
  const text = { type: "string" };
  const { values, positionals } = parseArgs({ allowPositionals: true, options: { version: text, since: text, top: text, sample: { ...text, multiple: true }, dsym: { ...text, multiple: true }, json: { type: "boolean" }, help: { type: "boolean", short: "h" } } });
  if (values.help) return console.log(usage);
  const [since, top] = [values.since, values.top].map((value) => (value === undefined ? undefined : Number(value)));
  if (!positionals.length && !values.sample) throw new Error("name a telemetry .jsonl file or a --sample file (--help)");
  if (since !== undefined && !(since > 0)) throw new Error("--since takes a number of hours above 0");
  if (top !== undefined && !(Number.isSafeInteger(top) && top > 0)) throw new Error("--top takes a whole number above 0");
  const read = (path) => readFileSync(path, "utf8");
  const report = analyze({ logs: positionals.map(read), samples: values.sample?.map(read), dsyms: values.dsym, version: values.version, since, top });
  console.log(values.json ? JSON.stringify(report, null, 2) : markdown(report).trimEnd());
}

if (process.argv[1] && existsSync(process.argv[1]) && realpathSync(process.argv[1]) === import.meta.filename) {
  try {
    main();
  } catch (error) {
    console.error(`error: ${error.message}`);
    process.exitCode = 1;
  }
}
