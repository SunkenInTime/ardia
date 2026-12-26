import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

const patch = readFileSync(new URL("../../../engine/patches/chromium-mac-known-screens-off-main.patch", import.meta.url), "utf8");
const added = patch.slice(patch.indexOf("\n--- a/")).split("\n").filter((line) => /^\+(?!\+\+ )/.test(line)).map((line) => line.slice(1)).join("\n");
const screens = added.match(/struct ScreenKey \{[^]+?(?=\nbool MayAskAboutScreensOffMain)/)[0];

const kept = added.match(/constexpr size_t kMostUnpluggedScreensKept = .+;/)[0];

const whole = (start) => {
  const from = added.indexOf(start);
  assert.notEqual(from, -1, start);
  return added.slice(from, added.indexOf("\n}\n", from) + 3);
};
const building = ["ScreenKey KeyForScreen(", "ScreenDetails DetailsForScreen(", "std::vector<DisplayMac> BuildKnownDisplays("].map(whole).join("\n");

const program = (screens, building_ = building) => `
#import <Foundation/Foundation.h>
#include <algorithm>
#include <cstdio>
#include <string>
#include <vector>
#include <set>
#include <functional>
using CGDirectDisplayID = uint32_t;
@interface FakeScreen : NSObject
@property(class) NSArray<FakeScreen*>* screens;
@property NSDictionary* deviceDescription;
@property NSRect frame;
@property CGFloat backingScaleFactor;
@property int area;
@property std::string name;
@end
@implementation FakeScreen
static NSArray<FakeScreen*>* connected = nil;
+ (NSArray<FakeScreen*>*)screens { return connected; }
+ (void)setScreens:(NSArray<FakeScreen*>*)screens { connected = screens; }
@end
#define NSScreen FakeScreen
${kept}
${screens}
static int direct_questions = 0;
static ScreenDetails AskAboutScreen(NSScreen* s, CGDirectDisplayID) { direct_questions++; return {NSMakeRect(s.frame.origin.x, 0, 900, 900 - s.area), 60, 0, false, s.name}; }
struct DisplayMac { ScreenKey key; ScreenDetails details; };
static ScreenDetails DetailsForScreen(NSScreen* screen, KnownScreens& known);
static ScreenKey KeyForScreen(NSScreen* screen);
static DisplayMac BuildDisplayForScreen(NSScreen* screen, KnownScreens& known) { return {KeyForScreen(screen), DetailsForScreen(screen, known)}; }
${building_}
struct Monitor { std::string id; int number; int area; };
static ScreenKey Key(const Monitor& m) { return {(CGDirectDisplayID)m.number, NSMakeRect(m.number * 1000, 0, 900, 900), 1, @{@"NSScreenNumber" : @(m.number)}}; }
static ScreenDetails Truth(const Monitor& m) { return {NSMakeRect(m.number * 1000, 0, 900, 900 - m.area), 60, 0, false, m.id}; }
struct World {
  std::vector<Monitor> plugged{{"A", 1, 10}, {"B", 2, 10}};
  KnownScreens known{true};
  std::vector<ScreenAnswer> question; bool open = false, answered_since_notice = true;
  std::vector<std::pair<ScreenKey, ScreenDetails>> shown;
  int direct = 0, lists = 0, open_questions = 0, most_open = 0, rebuilds_without_change = 0;
  void Build() {
    NSMutableArray<NSScreen*>* now = [NSMutableArray new];
    for (auto& m : plugged) {
      NSScreen* screen = [NSScreen new];
      const ScreenKey key = Key(m);
      screen.deviceDescription = key.description; screen.frame = key.frame; screen.backingScaleFactor = key.scale; screen.area = m.area; screen.name = m.id;
      [now addObject:screen];
    }
    NSScreen.screens = now;
    direct_questions = 0;
    std::vector<DisplayMac> displays = BuildKnownDisplays(known);
    if (displays.empty()) {
      lists++;
      std::vector<ScreenKey> listed;
      for (NSScreen* screen in now) { displays.push_back(BuildDisplayForScreen(screen, known)); listed.push_back(KeyForScreen(screen)); }
      known.SetListed(listed);
    }
    direct += direct_questions;
    shown.clear();
    for (auto& display : displays) shown.push_back({display.key, display.details});
  }
  void Ask() { if (!known.Ask()) return; open = true; open_questions++; most_open = std::max(most_open, open_questions); question.clear(); for (auto& m : plugged) question.push_back({nil, Key(m), Truth(m)}); }
  void Notice() { Build(); Ask(); }
  void Answer(bool nonsense) {
    if (!open) return;
    auto got = question; if (nonsense) for (auto& a : got) a.details.visible_frame = NSZeroRect;
    open = false; open_questions--;
    auto out = known.Answer(got);
    if (out.changed) Build();
    if (out.ask_again) Ask();
  }
  void Late() { if (known.GiveUpWaiting()) Build(); }
  bool Right() { if (shown.size() != plugged.size()) return false; for (size_t i = 0; i < shown.size(); i++) { auto t = Truth(plugged[i]); if (shown[i].second.name != t.name || !NSEqualRects(shown[i].second.visible_frame, t.visible_frame)) return false; } return true; }
};
int main() {
  const int kinds = 9, length = 5; long total = 1, bad = 0, many = 0, loops = 0, spoiled = 0, late = 0, returned = 0, stuck = 0; for (int i = 0; i < length; i++) total *= kinds;
  for (long code = 0; code < total; code++) @autoreleasepool {
    World w; w.Build(); w.direct = 0; bool overdue = false, sensible = true; long c = code;
    for (int i = 0; i < length; i++, c /= kinds) {
      int k = c % kinds; const bool right = w.Right();
      switch (k) {
        case 0: w.plugged[0].area += 7; w.Notice(); break;
        case 1: w.plugged[0].id += "x"; w.Notice(); break;
        case 2: if (w.plugged.size() > 1) w.plugged.pop_back(); w.Notice(); break;
        case 3: if (w.plugged.size() < 2) { w.plugged.push_back({"C" + std::to_string(i), 2, 20}); const int asked = w.direct; w.Notice(); returned += sensible && w.direct != asked; } else w.Notice(); break;
        case 4: w.Notice(); break;
        case 5: w.Answer(false); break;
        case 6: w.Answer(true); break;
        case 7: w.Late(); break;
        case 8: if (w.plugged.size() > 1) std::swap(w.plugged[0].id, w.plugged[1].id); w.Notice(); break;
      }
      if ((k == 5 || k == 6) && right && !w.Right() && true) spoiled++;
      if (k == 6 || k == 7) sensible = false;
      if (k == 7 && w.open) overdue = true;
      if (k == 5 || k == 6) overdue = false;
      if (overdue && !w.Right() && true) late++;
    }
    int turns = 0; while (w.open && turns < 10) { w.Answer(false); turns++; }
    if (turns > 2) loops++;
    if (w.most_open > 1) many++;
    bad += !w.Right();
    w.direct = 0; w.Notice(); stuck += w.direct != 0;
  }
  World quiet; quiet.Build(); quiet.direct = quiet.lists = 0; for (int i = 0; i < 50; i++) { quiet.Notice(); quiet.plugged[0].area++; } int asked = quiet.direct;
  World busy; busy.Build(); busy.direct = 0; size_t most = 0; int forgotten = 0;
  for (int i = 0; i < 39; i++) {
    busy.plugged.push_back({"visitor", 10 + i, 10}); busy.Notice(); busy.Answer(false); forgotten += busy.direct != 1; busy.direct = 0;
    busy.plugged.pop_back(); busy.Notice(); busy.Answer(false); forgotten += busy.direct != 0; busy.direct = 0;
    most = std::max(most, busy.known.EverListed().size());
  }
  World desks; const Monitor second = desks.plugged[1]; desks.Build();
  desks.plugged.pop_back(); desks.Notice(); desks.Answer(false);
  desks.plugged.push_back({"C", 3, 10}); desks.Notice(); desks.Answer(false);
  desks.plugged.back() = second; desks.direct = 0; desks.Notice(); returned += desks.direct;
  World twins; twins.plugged = {{"X", 1, 10}, {"X (2)", 2, 10}}; twins.Build(); twins.plugged = {{"X", 2, 10}}; twins.Notice(); twins.Answer(false);
  printf("%ld %ld %ld %ld %ld %ld %ld %ld %d %d %zu %d %d", total, bad, many, loops, spoiled, late, returned, stuck, asked, forgotten, most, !twins.Right(), quiet.lists);
}
`;

const after = patch.slice(patch.indexOf("\n--- a/")).split("\n").filter((line) => /^[ +](?!\+\+ )/.test(line)).map((line) => line.slice(1)).join("\n");
const waiting = after.match(/  void AskAboutKnownScreens\(\) \{[^]+?  void OnScreenAnswerOverdue\(\) \{[^]+?\n  \}\n/)[0];
const limit = added.match(/constexpr base::TimeDelta kScreenAnswerTimeout = .+;/)[0];

const clock = (waiting) => `
#import <Foundation/Foundation.h>
#include <algorithm>
#include <functional>
#include <memory>
#include <string>
#include <vector>
#define FROM_HERE 0
using CGDirectDisplayID = uint32_t;
@interface FakeScreen : NSObject
@property(class, readonly) NSArray<FakeScreen*>* screens;
@end
@implementation FakeScreen
+ (NSArray<FakeScreen*>*)screens { static NSArray* one = @[ [FakeScreen new] ]; return one; }
@end
#define NSScreen FakeScreen
namespace base {
using TimeDelta = double;
constexpr double Seconds(double seconds) { return seconds; }
double now = 0;
struct OneShotTimer {
  double due = -1;
  std::function<void()> act;
  bool IsRunning() const { return due >= 0; }
  void Start(int, double after, std::function<void()> then) { due = now + after; act = then; }
  void Stop() { due = -1; }
  void Tick() { if (IsRunning() && now >= due) { due = -1; act(); } }
};
struct MayBlock {};
enum class TaskPriority { USER_VISIBLE };
enum class TaskShutdownBehavior { CONTINUE_ON_SHUTDOWN };
struct TaskTraits { MayBlock block; TaskPriority priority; TaskShutdownBehavior shutdown; };
struct Runner {
  std::vector<std::function<void()>> open;
  void PostTaskAndReplyWithResult(int, auto ask, auto reply) { open.push_back([=] { reply(ask()); }); }
};
struct ThreadPool { static std::shared_ptr<Runner> CreateSequencedTaskRunner(TaskTraits) { return std::make_shared<Runner>(); } };
template <class T> struct WeakPtrFactory { T* self; T* GetWeakPtr() { return self; } };
template <class T> std::function<void()> BindOnce(void (T::*act)(), T* self) { return [=] { (self->*act)(); }; }
template <class T, class A> auto BindOnce(void (T::*act)(A), T* self) { return [=](A given) { (self->*act)(given); }; }
template <class R, class A> auto BindOnce(R (*ask)(A), A&& given) { return [=] { return ask(given); }; }
}
${limit}
${kept}
${screens}
ScreenKey KeyForScreen(NSScreen*) { return {1, NSMakeRect(0, 0, 900, 900), 1, @{}}; }
const ScreenDetails kTruth = {NSMakeRect(0, 0, 900, 890), 60, 0, false, "A"};
std::vector<ScreenAnswer> AskAboutScreens(std::vector<ScreenAnswer> screens) { for (auto& each : screens) each.details = kTruth; return screens; }
struct ScreenMac {
  KnownScreens known_screens_{true};
  std::shared_ptr<base::Runner> screen_questions_;
  base::OneShotTimer screen_answer_timer_;
  base::WeakPtrFactory<ScreenMac> weak_factory_{this};
  double first_direct = -1, last_direct = -1;
  void OnNSScreensMayHaveChanged() { if (!known_screens_.Find(KeyForScreen(nil))) { last_direct = base::now; if (first_direct < 0) first_direct = base::now; known_screens_.Learn(KeyForScreen(nil), kTruth); } }
${waiting}
  void Notice() { OnNSScreensMayHaveChanged(); AskAboutKnownScreens(); }
  void Answer() { if (screen_questions_ && !screen_questions_->open.empty()) { auto next = screen_questions_->open.front(); screen_questions_->open.erase(screen_questions_->open.begin()); next(); } }
};
double Run(double until, double notice_every, double answer_every, double* last = nullptr) {
  base::now = 0;
  ScreenMac mac;
  mac.known_screens_.Learn(KeyForScreen(nil), kTruth);
  for (int step = 0; step <= until * 4; step++) {
    base::now = step / 4.0;
    if (step % int(notice_every * 4) == 0) mac.Notice();
    if (answer_every && step && step % int(answer_every * 4) == 0) mac.Answer();
    mac.screen_answer_timer_.Tick();
  }
  if (last) *last = mac.last_direct;
  return mac.first_direct;
}
int main() {
  double last = 0;
  const double never = Run(30, 100, 0), overtaken = Run(30, 0.5, 0.75), quick = Run(30, 9, 4), late = Run(60, 4, 13, &last);
  printf("%g %g %g %g %g", never, overtaken, quick, late, last);
}
`;

function run(source) {
  const scratch = mkdtempSync(join(tmpdir(), "ardia-known-screens-"));
  const binary = join(scratch, "screens");
  return new Promise((resolve, reject) => {
    const compile = execFile("clang++", ["-std=c++20", "-fobjc-arc", "-O2", "-x", "objective-c++", "-", "-framework", "Foundation", "-o", binary], { timeout: 60_000 }, (error) => {
      if (error) return reject(error);
      execFile(binary, { encoding: "utf8", timeout: 60_000 }, (failed, output) => (failed ? reject(failed) : resolve(output.split(" ").map(Number))));
    });
    compile.stdin.end(source);
  }).finally(() => rmSync(scratch, { recursive: true, force: true }));
}

const without = (from, to = "") => {
  assert.equal(screens.split(from).length, 2, from);
  return screens.replace(from, () => to);
};
const COUNTS = ["orders", "wrong at the end", "two questions at once", "endless questions", "right values spoiled by an answer", "wrong after giving up", "direct questions for a screen that came back", "still direct after an answer", "direct questions for known screens", "forgotten screens that are still connected", "screens remembered", "an old name for the twin that stays", "times the list of displays was asked for with only known screens"];
const broken = {
  "another monitor under an old number, or a new name": [without(" || fresh.name != known.name"), "wrong at the end"],
  "a notice during a question": [without("      ask_again_ = true;\n"), "wrong at the end"],
  "a changed value": [without("      changed |= !NSEqualRects", "      changed |= false && !NSEqualRects"), "wrong at the end"],
  "an answer that makes no sense": [without("!fresh.Plausible(answer.key)", "false"), "right values spoiled by an answer"],
  "dropping an answer that a newer change has overtaken": [without("      return {.changed = false, .ask_again = true};\n    }\n", "      again = true;\n    }\n").replace("    asking_ = false;\n    if", "    bool again = false;\n    asking_ = false;\n    if").replace("{.changed = changed, .ask_again = false}", "{.changed = changed, .ask_again = again}"), "right values spoiled by an answer"],
  "one question at a time": [without("    if (asking_) {\n      ask_again_ = true;\n      return false;\n    }\n"), "two questions at once"],
  "no answer for too long": [without("    overdue_ = asking_;\n", "    overdue_ = false;\n"), "wrong after giving up"],
  "back to the worker after a late answer": [without("    overdue_ = false;\n    bool changed", "    bool changed"), "still direct after an answer"],
  "remembering a screen that's unplugged": [without("    kept.insert(kept.end(), unplugged.begin(), unplugged.end());\n"), "direct questions for a screen that came back"],
  "the names of identical monitors": [without(" || fresh.name != known.name"), "an old name for the twin that stays"],
  "known screens at all": [without("if (!enabled_ || overdue_) {", "if (true) {"), "direct questions for known screens"],
};

test("every order of up to five screen events ends with the right values and never asks twice at once or on the main thread for a known screen", { skip: process.platform !== "darwin" && "macOS only" }, async () => {
  const [good, ...bad] = await Promise.all([run(program(screens)), ...Object.values(broken).map(([changed]) => run(program(changed)))]);
  assert.deepEqual(good, [9 ** 5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 19, 0, 0], COUNTS.join(", "));
  const endless = await run(program(without(" && unplugged.size() < kMostUnpluggedScreensKept")));
  assert.equal(endless[COUNTS.indexOf("screens remembered")], 41, "without the limit every unplugged screen would be kept");
  const listing = await run(program(screens, building.replace("if (in_order.size() != screens.count) {", "if (true) {")));
  assert.equal(listing[COUNTS.indexOf("times the list of displays was asked for with only known screens")], 50, "without the shortcut every change would ask for the list");
  Object.entries(broken).forEach(([protection, [, count]], index) => assert.ok(bad[index][COUNTS.indexOf(count)] > 0, `without "${protection}" there would be ${count}`));
});

test("ten seconds without an answer that counts, and macOS is asked directly", { skip: process.platform !== "darwin" && "macOS only" }, async () => {
  const changed = (from, to = "") => {
    assert.equal(waiting.split(from).length, 2, from);
    return run(clock(waiting.replace(from, () => to)));
  };
  const [good, unlimited, restarted, carried] = await Promise.all([
    run(clock(waiting)),
    changed("    if (known_screens_.GiveUpWaiting()) {\n", "    if (false) {\n"),
    changed("if (!screen_answer_timer_.IsRunning()) {", "if (true) {"),
    changed("    screen_answer_timer_.Stop();\n"),
  ]);
  assert.deepEqual(good.slice(0, 4), [10, 10, -1, 10], "first direct question at: no answer at all, every answer overtaken by a change, answers after 3 or 4 s, answers after 13 s");
  assert.equal(unlimited[0], -1, "without the limit it would never ask directly");
  assert.notEqual(restarted[1], 10, "a repeated question must not restart the limit");
  assert.notDeepEqual(carried.slice(0, 4), good.slice(0, 4), "an answer must end the limit");
});

test("every display build starts from the known screens, and every notice asks the worker again", () => {
  assert.match(after, /BuildDisplaysFromQuartz\(KnownScreens& known\) \{\n[^\n]*\n  if \(std::vector<DisplayMac> displays = BuildKnownDisplays\(known\);\n\s+!displays\.empty\(\)\) \{\n    return displays;/);
  assert.match(after, /listed\.push_back\(KeyForScreen\(foundScreen->second\)\);[^]+?\n  known\.SetListed\(listed\);/);
  assert.match(after, /OnNSScreensMayHaveChanged\(\);\n      AskAboutKnownScreens\(\);\n    \};/);
  assert.match(after, /screen_mac->OnNSScreensMayHaveChanged\(\);\n    screen_mac->AskAboutKnownScreens\(\);/);
  const asks = after.replace(whole("ScreenDetails AskAboutScreen("), "").split("\n").filter((line) => !line.trim().startsWith("//")).join("\n");
  assert.doesNotMatch(asks, /\.visibleFrame|minimumRefreshInterval|maximumFramesPerSecond|localizedName|CGDisplayRotation\(|CGDisplayIsBuiltin\(/, "only one function asks these");
});

test("the questions that block the main thread from a worker never reach it", () => {
  const worker = added.match(/ScreenDetails AskAboutScreen[^]+?(?=\nScreenDetails DetailsForScreen)/)[0];
  assert.doesNotMatch(worker, /CGDisplayCopyDisplayMode|CGDisplayUsesForceToGray/);
  assert.doesNotMatch(added.match(/struct ScreenKey[^]+?\n\};/)[0] + added.match(/ScreenKey KeyForScreen[^]+?\n\}/)[0], /visibleFrame|CGDisplay\w+\(|minimumRefresh|localizedName/, "recognising a screen never asks the window server");
});
