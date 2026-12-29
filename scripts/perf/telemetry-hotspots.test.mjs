import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { analyze, markdown, parseSample, percentile, readEvents, shortName, symbolicate } from "./telemetry-hotspots.mjs";

const script = fileURLToPath(new URL("./telemetry-hotspots.mjs", import.meta.url));
const NOW = Date.UTC(2026, 11, 27, 12);
const HOUR = 3600000;
const APP = "aaaaaaaa-1111-2222-3333-444444444444";
const ENGINE = "bbbbbbbb-1111-2222-3333-444444444444";

let nextId = 0;
const row = (event, properties, { at = NOW, version = "0.2.53" } = {}) =>
  JSON.stringify({ at, kind: "event", sent: true, event, uuid: `id-${nextId++}`, properties: { $app_version: version, ...properties } });
const drop = (properties, options) => row("app_fps_drop", {
  window_kind: "main", activity: "scroll", component: "sidebar", request_line: 120, target_hz: 100, fps_source: "displayed",
  fps: 25, frame_gap_us: 40000, work_us: 2000, pre_draw_wait_us: 1000, between_frames_us: 500, missed_refreshes: 4, ...properties,
}, options);
const freeze = (properties) => row("app_freeze", {
  freeze_ms: 500, freeze_ongoing: false, cause: "app_code", wait: "cpu", freeze_images: [{ name: "Ardia", uuid: APP }, { name: "Chromium Framework", uuid: ENGINE }], ...properties,
});

const SAMPLE = `Analysis of sampling Ardia (pid 42) every 1 millisecond
Process:         Ardia [42]
Path:            /Users/someone/Ardia.app/Contents/MacOS/Ardia
----

Call graph:
    100 Thread_1   DispatchQueue_1: com.apple.main-thread  (serial)
    + 100 start  (in dyld) + 6652  [0x197030d7c]
    +   100 ???  (in Ardia)  load address 0x100000000 + 0x1001  [0x100001001]
    +     70 ???  (in Ardia)  load address 0x100000000 + 0x2001  [0x100002001]
    +     ! 40 ???  (in Ardia)  load address 0x100000000 + 0x2001  [0x100002001]
    +     ! : 40 ???  (in Ardia)  load address 0x100000000 + 0x3000  [0x100003000,0x100003010]
    +     ! 20 _platform_memmove  (in libsystem_platform.dylib) + 96  [0x197200060]
    +     30 mach_msg2_trap  (in libsystem_kernel.dylib) + 8  [0x1970c0008]
    500 Thread_2: Worker
      500 worker_only  (in Ardia) + 4  [0x100009000]

Total number in stack (recursive counted multiple, when >=5):
        999 not_a_frame  (in Ardia) + 0  [0x100000000]

Sort by top of stack, same collapsed (when >= 5):
        mach_msg2_trap  (in libsystem_kernel.dylib)        30

Binary Images:
       0x100000000 -        0x100ffffff +dev.ardia.browser (0.2.53 - 42) <${APP.toUpperCase()}> /Users/someone/Ardia.app/Contents/MacOS/Ardia
       0x197000000 -        0x1970bec83  dyld (1.0.0 - 27104) <D8104ED6-185E-3A2F-AD71-B91EDDBE2598> /usr/lib/dyld
       0x1970bf000 -        0x1970fda5b  libsystem_kernel.dylib (13432.41.4) <F2BCEB9A-0FEC-3C92-B6EA-8E37157050A8> /usr/lib/system/libsystem_kernel.dylib
       0x197200000 -        0x197207fff  libsystem_platform.dylib (359.40.1) <C5E656B3-84B5-368D-A6E7-CCC1A736FB75> /usr/lib/system/libsystem_platform.dylib
`;

const NAMES = {
  "0x1000": "ardia_app::main::h0123456789abcdef (in Ardia) (main.rs:10)",
  "0x2000": "<ardia_ui::pager::Pager<T> as gpui::element::Element>::paint (in Ardia) (pager.rs:77)",
  "0x3000": "ardia_ui::glass::liquid::draw (in Ardia) (liquid_glass.rs:1492)",
};

function tools(names = NAMES, uuid = APP) {
  const calls = [];
  const run = (command, args) => {
    calls.push([command, ...args]);
    if (command === "dwarfdump") return `UUID: ${uuid.toUpperCase()} (arm64) /symbols/My App.dSYM/Contents/Resources/DWARF/Ardia\n`;
    return `${args.slice(args.indexOf("-offset") + 1).map((offset) => names[offset] ?? offset).join("\n")}\n`;
  };
  return { calls, run, demangler: (list) => list };
}

test("percentiles use the nearest recorded value and ignore missing ones", () => {
  assert.equal(percentile([], 0.5), null);
  assert.equal(percentile([null, undefined, "7"], 0.5), null);
  assert.equal(percentile([30, 10, 20], 0.5), 20);
  assert.equal(percentile(Array.from({ length: 100 }, (_, i) => i + 1), 0.95), 95);
  assert.equal(percentile([5, 3, 9], 0), 3);
  assert.equal(percentile([5, 3, 9], 1), 9);
});

test("events are filtered by version and age, counted once, and broken lines are reported", () => {
  const twice = drop({});
  const text = [
    twice, twice, drop({}, { version: "0.2.52" }), drop({}, { at: NOW - 3 * HOUR }), row("app_launched", {}), "null", "", '{"at":17',
  ].join("\n");
  assert.equal(readEvents([text]).events.length, 3);
  assert.equal(readEvents([text]).unreadable, 1);
  assert.equal(readEvents([text, text], { version: "0.2.53" }).events.length, 2);
  assert.equal(readEvents([text], { version: "0.2.53", since: 2, now: NOW }).events.length, 1);
});

test("FPS drops group by activity, component and line, busiest first, with their spread", () => {
  const { fps_drops } = analyze({ logs: [[
    drop({ fps: 10, work_us: 30000 }), drop({ fps: 20, work_us: 20000 }), drop({ fps: 40, work_us: 5000, missed_refreshes: 9 }, { version: "0.2.54" }),
    drop({ request_line: 121 }), drop({ activity: "tab_drag" }), drop({ fps: null }), drop({ target_hz: 0 }),
  ].join("\n")] });
  assert.deepEqual(fps_drops.map((cluster) => [cluster.activity, cluster.component, cluster.request_line, cluster.count]), [
    ["scroll", "sidebar", 120, 3], ["scroll", "sidebar", 121, 1], ["tab_drag", "sidebar", 120, 1],
  ]);
  assert.deepEqual(fps_drops[0].fps, { min: 10, count: 3, p50: 20, p95: 40 });
  assert.deepEqual(fps_drops[0].work_us, { min: 5000, count: 3, p50: 20000, p95: 30000 });
  assert.equal(fps_drops[0].missed_refreshes.p95, 9);
  assert.deepEqual(fps_drops[0].versions, ["0.2.53", "0.2.54"]);
});

test("a drop is bound by work or by waiting when that alone is over its own refresh budget", () => {
  const bound = (...drops) => analyze({ logs: [drops.map((properties) => drop(properties)).join("\n")] }).fps_drops[0];
  assert.equal(bound({ work_us: 10001 }).bound, "CPU");
  assert.equal(bound({ work_us: 10000 }).bound, "neither");
  assert.equal(bound({ work_us: 10000, target_hz: 120 }).bound, "CPU");
  assert.equal(bound({ pre_draw_wait_us: 14000 }).bound, "wait");
  assert.equal(bound({ work_us: 20000, pre_draw_wait_us: 14000 }).bound, "CPU + wait");
  const mixed = bound({ work_us: 20000 }, {}, {}, { pre_draw_wait_us: 20000 });
  assert.deepEqual([mixed.bound, mixed.cpu_over_budget, mixed.wait_over_budget], ["neither", 1, 1]);
  const old = bound({ work_us: 20000, pre_draw_wait_us: undefined });
  assert.deepEqual([old.bound, old.pre_draw_wait_us.p50], ["CPU", null]);
});

test("free text in a log never reaches the report", () => {
  const secret = "https://private.example/a | b";
  const report = analyze({ logs: [[
    drop({ activity: secret, component: secret, request_line: secret, title: secret }, { version: secret }), freeze({ cause: secret, wait: secret, freeze_frames: "s10" }),
    row("profile_switched", { switch_ms: 5, via: secret }), row("perf_launch", { cold: true, [`${secret}_ms`]: 4, usable_ms: 9 }),
  ].join("\n")] });
  assert.doesNotMatch(JSON.stringify(report) + markdown(report), /private/);
  assert.equal(report.fps_drops[0].component, "unknown");
  assert.equal(report.fps_drops[0].request_line, null);
});

test("profile switches and launches report p50 and p95, launches split into cold and warm", () => {
  const report = analyze({ logs: [[
    ...Array.from({ length: 20 }, (_, i) => row("profile_switched", { switch_ms: i + 1, via: i < 15 ? "swipe" : "switcher", profiles: 3 })),
    row("perf_launch", { cold: true, startup_ms: 100, usable_ms: 900, tabs: 4 }), row("perf_launch", { cold: false, startup_ms: 40, usable_ms: 300, tab_paint_ms: null }),
  ].join("\n")] });
  assert.deepEqual(report.profile_switches, [
    { via: "all", count: 20, p50: 10, p95: 19 }, { via: "swipe", count: 15, p50: 8, p95: 15 }, { via: "switcher", count: 5, p50: 18, p95: 20 },
  ]);
  assert.deepEqual([report.launches.count, report.launches.unknown], [2, 0]);
  assert.deepEqual(report.launches.marks.map(({ mark, cold, warm }) => [mark, cold.p50, warm.p50]), [["startup_ms", 100, 40], ["usable_ms", 900, 300]]);
});

test("a launch not known to be cold or warm counts only in the total", () => {
  const { launches } = analyze({ logs: [[true, false, null, undefined].map((cold, i) => row("perf_launch", { cold, usable_ms: 100 * (i + 1) })).join("\n")] });
  assert.deepEqual([launches.count, launches.unknown], [4, 2]);
  const [{ all, cold, warm }] = launches.marks;
  assert.deepEqual([all.count, cold, warm], [4, { count: 1, p50: 100, p95: 100 }, { count: 1, p50: 200, p95: 200 }]);
});

test("Rust, C++ and Objective-C names are shortened without losing which function they are", () => {
  for (const [symbol, short] of [
    ["ardia_ui::sidebar::live_folders::render::h0123456789abcdef", "ardia_ui::sidebar::live_folders::render"],
    ["ardia_ui[1a2b3c4d5e6f7a8b]::pager::Pager::<gpui[1a2b3c4d5e6f7a8b]::App>::paint", "ardia_ui::pager::Pager::paint"],
    ["_$LT$gpui..elements..div..Div$u20$as$u20$gpui..element..Element$GT$::paint::h0123456789abcdef", "<gpui::elements::div::Div as Element>::paint"],
    ["<gpui::elements::div::Div as gpui::element::Element>::paint::{{closure}}", "<gpui::elements::div::Div as Element>::paint::{closure}"],
    ["<ardia_ui::pager::Pager<T>>::paint::{closure#2}", "ardia_ui::pager::Pager::paint::{closure}"],
    ["<&mut a::F as core::ops::FnOnce<(b::A,)>>::call_once", "<&mut a::F as FnOnce>::call_once"],
    ["<<a::B as c::D>::E as f::G>::h", "<<a::B as D>::E as G>::h"],
    ["gpui::view::_$LT$impl$u20$gpui..Element$u20$for$u20$gpui..View$LT$V$GT$$GT$::paint::h0123456789abcdef", "gpui::view::{impl gpui::Element for gpui::View}::paint"],
    ["ardia_ui::operator::apply::<T>", "ardia_ui::operator::apply"],
    ["core::ptr::drop_in_place<alloc::boxed::Box<dyn Fn() -> a::B>>", "core::ptr::drop_in_place"],
    ["base::internal::Invoker<base::Bind<void (*)()>, void ()>::Run(base::Base*)", "base::internal::Invoker::Run"],
    ["content::(anonymous namespace)::Start(int)", "content::{anonymous}::Start"],
    ["std::operator<<(std::ostream&, char)", "std::operator<<(std::ostream&, char)"],
    ["-[NSView(Layout) layout:]", "-[NSView(Layout) layout:]"],
    ["mach_msg2_trap", "mach_msg2_trap"],
  ]) assert.equal(shortName(symbol), short);
});

test("a sample file gives only its main thread, with self time, load addresses and return addresses", () => {
  const { total, frames } = parseSample(SAMPLE);
  assert.equal(total, 100);
  assert.deepEqual(frames.map(({ name, count, self }) => [name, count, self]), [
    ["start", 100, 0], ["???", 100, 0], ["???", 70, 10], ["???", 40, 0], ["???", 40, 40], ["_platform_memmove", 20, 20], ["mach_msg2_trap", 30, 30],
  ]);
  assert.deepEqual([frames[1].uuid, frames[1].offset, frames[1].returns, frames[1].own], [APP, 0x1001, true, true]);
  assert.deepEqual([frames[4].offset, frames[4].returns], [0x3000, undefined]);
  assert.equal(frames[0].own, false);
  assert.throws(() => parseSample("not a sample"), /no main thread/);
});

test("a dSYM names the sampled frames, and recursion counts once in the time inside a function", () => {
  const { calls, ...injected } = tools();
  const { sample } = analyze({ samples: [SAMPLE, SAMPLE], dsyms: ["/symbols/My App.dSYM"] }, injected);
  assert.deepEqual(calls, [
    ["dwarfdump", "--uuid", "/symbols/My App.dSYM"],
    ["atos", "-arch", "arm64", "-o", "/symbols/My App.dSYM/Contents/Resources/DWARF/Ardia", "-offset", "0x1000", "0x2000", "0x3000"],
  ]);
  assert.equal(sample.samples, 200);
  assert.deepEqual(sample.inclusive.map(({ name, inclusive, inclusive_pct, place }) => [name, inclusive, inclusive_pct, place]), [
    ["ardia_app::main", 200, 100, "main.rs:10"], ["<ardia_ui::pager::Pager as Element>::paint", 140, 70, "pager.rs:77"], ["ardia_ui::glass::liquid::draw", 80, 40, "liquid_glass.rs:1492"],
  ]);
  assert.deepEqual(sample.self.map(({ name, self }) => [name, self]), [
    ["ardia_ui::glass::liquid::draw", 80], ["mach_msg2_trap", 60], ["_platform_memmove", 40], ["<ardia_ui::pager::Pager as Element>::paint", 20],
  ]);
});

test("frames without a dSYM, or that atos can't name, keep their image and offset", () => {
  const named = (options, injected) => analyze({ samples: [SAMPLE], ...options }, injected).sample.inclusive.map(({ name }) => name);
  assert.deepEqual(named({}, tools()), ["Ardia + 0x1001", "Ardia + 0x2001", "Ardia + 0x3000"]);
  assert.deepEqual(named({ dsyms: ["a.dSYM"] }, tools({ "0x1000": NAMES["0x1000"], "0x2000": "0x2000 (in Ardia)" })), ["ardia_app::main", "Ardia + 0x2001", "Ardia + 0x3000"]);
});

test("a dSYM from another build is refused before atos can give wrong names", () => {
  const { calls, run } = tools(NAMES, ENGINE);
  assert.throws(() => symbolicate(parseSample(SAMPLE).frames, ["/symbols/Old.dSYM"], run), /Old\.dSYM is from another build/);
  assert.equal(calls.length, 1);
});

test("an app dSYM is accepted when Chromium is the innermost frame, or when no stack runs through the app", () => {
  const analyzed = (properties, uuid) => analyze({ logs: [freeze(properties)], dsyms: ["/symbols/Ardia.app.dSYM"] }, tools(NAMES, uuid));
  for (const properties of [{ freeze_frames: "C500 A1001" }, { freeze_frames: "A1001", freeze_late_frames: "C500" }]) {
    const { freezes, scope } = analyzed(properties);
    assert.deepEqual([freezes[0].name, scope.unused_dsyms], ["Chromium Framework + 0x500", []]);
    assert.throws(() => analyzed(properties, ENGINE.replaceAll("b", "c")), /from another build/);
  }
  const unused = analyzed({ freeze_frames: "C500" });
  assert.deepEqual(unused.scope.unused_dsyms, ["Ardia.app.dSYM"]);
  assert.match(markdown(unused), /Ardia\.app\.dSYM wasn't used/);
});

test("functions that only differ in what the short name leaves out stay apart, and show it", () => {
  const [a, b] = ["core::ptr::drop_in_place<a::A>", "core::ptr::drop_in_place<b::B>"];
  const { sample } = analyze({ samples: [SAMPLE], dsyms: ["a.dSYM"] }, tools({ "0x1000": `${a} (in Ardia) (a.rs:1)`, "0x2000": `${b} (in Ardia) (b.rs:2)`, "0x3000": "x::run::<T>::{closure#0} (in Ardia)" }));
  assert.deepEqual(sample.inclusive.map(({ name, inclusive, place }) => [name, inclusive, place]), [[a, 100, "a.rs:1"], [b, 70, "b.rs:2"], ["x::run::{closure}", 40, null]]);
  const logs = [[freeze({ freeze_frames: "A1000" }), freeze({ freeze_frames: "A2000" })].join("\n")];
  const closures = tools({ "0x1000": "x::run::{closure#0} (in Ardia)", "0x2000": "x::run::{closure#1} (in Ardia)" });
  assert.deepEqual(analyze({ logs, dsyms: ["a.dSYM"] }, closures).freezes.map(({ name, count }) => [name, count]), [["x::run::{closure#0}", 1], ["x::run::{closure#1}", 1]]);
});

test("the same unnamed offset in two builds is two places, and a named function is one across builds", () => {
  const builds = [{ name: "Ardia", uuid: APP }, { name: "Ardia", uuid: ENGINE }];
  const logs = [builds.map((image) => freeze({ freeze_images: [image], freeze_frames: "A3000" })).join("\n")];
  assert.deepEqual(analyze({ logs }).freezes.map(({ name, count }) => [name, count]), [[`Ardia + 0x3000 (build ${APP})`, 1], [`Ardia + 0x3000 (build ${ENGINE})`, 1]]);
  const samples = [SAMPLE, SAMPLE.replace(APP.toUpperCase(), ENGINE.toUpperCase())];
  const inclusive = (options, injected) => analyze({ samples, ...options }, injected).sample.inclusive.map((entry) => entry.inclusive);
  assert.deepEqual(inclusive({}), [100, 100, 70, 70, 40, 40]);
  const both = (command, args) => tools(NAMES, args.at(-1) === "new.dSYM" ? ENGINE : APP).run(command, args);
  assert.deepEqual(inclusive({ dsyms: ["old.dSYM", "new.dSYM"] }, { run: both, demangler: (list) => list }), [200, 140, 80]);
});

test("unnamed frames without image details stay apart by address and sample file, and the report says so", () => {
  const bare = SAMPLE.split("Binary Images:")[0];
  const report = analyze({ samples: [bare, bare] }, tools());
  const unnamed = report.sample.inclusive.filter(({ name }) => name.startsWith("Ardia at "));
  assert.deepEqual(unnamed.map(({ name, inclusive }) => [name, inclusive]), [
    ["Ardia at 0x100001001 (sample file 1)", 100], ["Ardia at 0x100001001 (sample file 2)", 100], ["Ardia at 0x100002001 (sample file 1)", 70],
    ["Ardia at 0x100002001 (sample file 2)", 70], ["Ardia at 0x100003000 (sample file 1)", 40], ["Ardia at 0x100003000 (sample file 2)", 40],
  ]);
  assert.match(markdown(report), /Sampled frames without an entry under Binary Images: 14\./);
  assert.doesNotMatch(markdown(analyze({ samples: [SAMPLE] }, tools())), /Binary Images/);
});

test("freezes group by their innermost app frame, named from the same dSYM", () => {
  const logs = [[
    freeze({ freeze_ms: 400, freeze_frames: "s99 A2001 A1001" }), freeze({ freeze_ms: 9000, freeze_ongoing: true, freeze_frames: "A3000 A1001", freeze_late_frames: "s98 A2001 A1001", wait: "lock" }),
    freeze({ freeze_ms: 700, freeze_frames: "C500 A1001", cause: "engine_code" }), freeze({ freeze_ms: 600, freeze_frames: "s1 s2", cause: "keychain" }),
  ].join("\n")];
  const { freezes } = analyze({ logs, dsyms: ["a.dSYM"] }, tools());
  assert.deepEqual(freezes.map(({ name, count, ongoing, max_ms }) => [name, count, ongoing, max_ms]), [
    ["<ardia_ui::pager::Pager as Element>::paint", 2, 1, 9000], ["Chromium Framework + 0x500", 1, 0, 700], ["system code (keychain)", 1, 0, 600],
  ]);
  assert.deepEqual([freezes[0].place, freezes[0].freeze_ms.p50, freezes[0].waits], ["pager.rs:77", 400, ["cpu", "lock"]]);
});

test("the Markdown has a table per finding, none for what's missing, and no local paths", () => {
  const logs = [[drop({ work_us: 20000 }), freeze({ freeze_frames: "A3000" }), row("profile_switched", { switch_ms: 12, via: "swipe" }), "broken"].join("\n")];
  const text = markdown(analyze({ logs, samples: [SAMPLE], dsyms: ["a.dSYM"], since: 24, now: NOW }, tools()));
  assert.match(text, /^## Performance hotspots\n\n3 telemetry events, last 24 h, versions: 0\.2\.53\. 1 unreadable lines skipped\.\n/);
  assert.match(text, /\| 1 \| scroll \| sidebar line 120 \| 1 \| CPU \(1 CPU, 0 wait\) \| 25\.0 \/ 25\.0 \/ 25\.0 \| 20\.0 \/ 20\.0 \/ 20\.0 \| 1\.0 \/ 1\.0 \/ 1\.0 \| 4 \/ 4 \/ 4 \| 0\.2\.53 \|/);
  assert.match(text, /\| 3 \| `ardia_ui::glass::liquid::draw` \| `liquid_glass\.rs:1492` \| Ardia \| 40 \| 40\.0% \|/);
  assert.doesNotMatch(text, /### Launches|someone|undefined|NaN|null/);
  for (const block of text.split("\n\n").filter((part) => part.startsWith("|"))) {
    assert.equal(new Set(block.trim().split("\n").map((line) => line.split(" |").length)).size, 1, block);
  }
});

test("the command prints help, Markdown or JSON, and refuses bad options", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "ardia-hotspots-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const log = join(dir, "2026-12-27.jsonl");
  const sample = join(dir, "sample.txt");
  writeFileSync(log, `${drop({})}\n${drop({ request_line: 9 })}\n`);
  writeFileSync(sample, SAMPLE);
  const run = (...args) => spawnSync(process.execPath, [script, ...args], { encoding: "utf8", timeout: 5000 });
  assert.match(run("--help").stdout, /^node scripts\/perf\/telemetry-hotspots\.mjs/);
  assert.match(run(log, "--sample", sample).stdout, /### FPS drops[^]*### Main thread/);
  const json = JSON.parse(run(log, "--json", "--top", "1", "--version", "0.2.53").stdout);
  assert.deepEqual([json.scope.events, json.fps_drops.length, json.sample], [2, 1, null]);
  for (const args of [[], [log, "--since", "soon"], [log, "--top", "0"], [log, "--unknown"], [join(dir, "missing.jsonl")]]) {
    const { status, stdout, stderr } = run(...args);
    assert.deepEqual([status, stdout, stderr.startsWith("error: ")], [1, "", true], args.join(" "));
  }
});
