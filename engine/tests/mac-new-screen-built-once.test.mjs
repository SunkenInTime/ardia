import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

const SOURCE = "ui/display/mac/screen_mac.mm";
const read = (path) => readFileSync(new URL(`../../engine/patches/${path}`, import.meta.url), "utf8");

const chromiumLookup = `  Display GetCachedDisplayForScreen(NSScreen* screen) const {
    for (const DisplayMac& display_mac : displays_mac_) {
      if (display_mac.ns_screen == screen)
        return display_mac.display;
    }`.split("\n");

function apply(file, patch) {
  const lines = patch.split("\n");
  let at = lines.indexOf(`+++ b/${SOURCE}`) + 1;
  while (lines[at]?.startsWith("@@")) {
    const [, before = "1", start, after = "1"] = lines[at++].match(/^@@ -\d+(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/);
    const old = [];
    const fresh = [];
    while (old.length < Number(before) || fresh.length < Number(after)) {
      const line = lines[at++];
      if (line[0] !== "+") old.push(line.slice(1));
      if (line[0] !== "-") fresh.push(line.slice(1));
    }
    const from = Number(start) - 1;
    old.forEach((line, index) => assert.equal(file[from + index] ?? line, line, `the patches disagree at line ${from + index + 1}`));
    file.length = Math.max(file.length, from + old.length);
    file.splice(from, old.length, ...fresh);
  }
}

function screenSource() {
  const [first, ...later] = read("series")
    .split("\n")
    .filter((line) => line.startsWith("chromium "))
    .map((line) => read(line.split(" ")[1]))
    .filter((patch) => patch.includes(`\n+++ b/${SOURCE}\n`));
  const file = [];
  apply(file, first);
  const log = file.indexOf('    DISPLAY_LOG(DEBUG) << "-[NSScreen screens] changed before notification.";');
  assert.notEqual(log, -1);
  chromiumLookup.forEach((line, index) => (file[log - 8 + index] ??= line));
  later.forEach((patch) => apply(file, patch));
  return Array.from(file, (line) => line ?? "").join("\n");
}

const source = screenSource();
const lookup = source.match(/  Display GetCachedDisplayForScreen\([^]+?\n  \}\n/)[0];
const update = source.match(/  void UpdateDisplays\(\) \{\n((?:.+\n)+)/)[1];
const members = [...source.matchAll(/^  (?:mutable )?std::vector<DisplayMac> (\w+);$/gm)];

const program = `
#include <cstdio>
#include <deque>
#include <iostream>
#include <set>
#include <vector>
#define __weak
#define DISPLAY_LOG(level) if (true) {} else std::cerr
struct FakeScreen { int monitor; int area; bool released; };
#define NSScreen FakeScreen
struct WeakScreen {
  NSScreen* held;
  operator NSScreen*() const { return held && !held->released ? held : nullptr; }
};
struct Display { int monitor; int area; };
struct DisplayMac { const Display display; const WeakScreen ns_screen; };
struct KnownScreens {};
static int builds = 0;
static std::vector<NSScreen*> connected;
static DisplayMac BuildDisplayForScreen(NSScreen* screen, KnownScreens&) {
  builds++;
  if (!screen) return {{0, 0}, {nullptr}};
  return {{screen->monitor, screen->area}, {screen}};
}
static std::vector<DisplayMac> BuildDisplaysFromQuartz(KnownScreens& known) {
  std::vector<DisplayMac> displays;
  for (NSScreen* screen : connected) displays.push_back(BuildDisplayForScreen(screen, known));
  return displays;
}
struct ScreenMac {
  mutable KnownScreens known_screens_;
  ${members.map(([line]) => line).join("\n")}
  size_t Kept() const { return ${members.map(([, name]) => `${name}.size()`).join(" + ")}; }
  void UpdateDisplays() {
${update}  }
${lookup}};
enum Event { kNewObjects, kOtherMonitor, kReusedNumber, kNewUnlisted, kNotice, kChangeAndNotice, kAskFirst, kAskSecond, kAskUnlisted, kAskNone, kEvents };
struct World {
  std::deque<FakeScreen> objects;
  ScreenMac mac;
  NSScreen* first = Make(1, 10);
  NSScreen* second = Make(2, 20);
  NSScreen* unlisted = Make(3, 30);
  std::set<int> listed;
  std::set<NSScreen*> built;
  int monitors = 3, wrong = 0, rebuilt = 0, kept_for_none = 0;
  World() { Notice(); }
  NSScreen* Make(int monitor, int area) { return &objects.emplace_back(FakeScreen{monitor, area, false}); }
  void Replace(NSScreen*& screen, int monitor, int area) { screen->released = true; screen = Make(monitor, area); }
  void Notice() {
    connected = {first, second};
    listed = {first->monitor, second->monitor};
    built.clear();
    mac.UpdateDisplays();
  }
  void Ask(NSScreen* screen) {
    const int before = builds;
    const size_t kept = mac.Kept();
    const Display got = mac.GetCachedDisplayForScreen(screen);
    if (!screen) {
      wrong += got.monitor != 0 && !listed.count(got.monitor);
      kept_for_none += mac.Kept() != kept;
      return;
    }
    wrong += got.monitor != screen->monitor || got.area != screen->area;
    if (builds != before) rebuilt += !built.insert(screen).second;
  }
  void Do(int event) {
    switch (event) {
      case kNewObjects: Replace(first, first->monitor, first->area); Replace(second, second->monitor, second->area); Replace(unlisted, unlisted->monitor, unlisted->area); break;
      case kOtherMonitor: Replace(second, ++monitors, second->area); break;
      case kReusedNumber: unlisted = Make(unlisted->monitor, unlisted->area + 1); break;
      case kNewUnlisted: Replace(unlisted, unlisted->monitor, unlisted->area); break;
      case kNotice: Notice(); break;
      case kChangeAndNotice: first->area++; second->area++; unlisted->area++; Notice(); break;
      case kAskFirst: Ask(first); break;
      case kAskSecond: Ask(second); break;
      case kAskUnlisted: Ask(unlisted); break;
      case kAskNone: Ask(nullptr); break;
    }
  }
};
int main() {
  World swapped;
  swapped.Do(kNewObjects);
  builds = 0;
  for (int question = 0; question < 100; question++) swapped.Do(kAskFirst);
  const int asked_100_times = builds;
  long orders = 1, wrong = 0, rebuilt = 0, kept_for_none = 0;
  for (int step = 0; step < 6; step++) orders *= kEvents;
  for (long order = 0; order < orders; order++) {
    World world;
    long rest = order;
    for (int step = 0; step < 6; step++, rest /= kEvents) world.Do(rest % kEvents);
    wrong += world.wrong;
    rebuilt += world.rebuilt;
    kept_for_none += world.kept_for_none;
  }
  printf("%d %ld %ld %ld %ld", asked_100_times, orders, wrong, rebuilt, kept_for_none);
}
`;

function run(code) {
  const scratch = mkdtempSync(join(tmpdir(), "ardia-new-screen-"));
  try {
    const binary = join(scratch, "screens");
    execFileSync(process.env.CXX ?? "c++", ["-std=c++20", "-O2", "-x", "c++", "-", "-o", binary], { input: code, timeout: 120_000 });
    return execFileSync(binary, { encoding: "utf8", timeout: 60_000 }).split(" ").map(Number);
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
}

test("a screen macOS swapped in before its notice is built once, and is never answered with another monitor", () => {
  const [builds, orders, wrong, rebuilt, keptForNone] = run(program);
  assert.equal(builds, 1, `100 questions about one new screen object built its display ${builds} times`);
  assert.deepEqual(
    [orders, wrong, rebuilt, keptForNone],
    [10 ** 6, 0, 0, 0],
    "orders of six events, answers for another monitor or with old values, screens built twice between notices, entries kept for no screen",
  );
});
