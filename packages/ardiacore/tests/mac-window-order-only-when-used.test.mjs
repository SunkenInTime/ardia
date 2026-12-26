import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

const read = (path) => readFileSync(new URL(`../../../${path}`, import.meta.url), "utf8");
const macOnly = { skip: process.platform !== "darwin" && "macOS only" };

function run(source) {
  const scratch = mkdtempSync(join(tmpdir(), "ardia-window-order-"));
  try {
    const binary = join(scratch, "order");
    execFileSync("clang++", ["-std=c++20", "-fobjc-arc", "-x", "objective-c++", "-", "-framework", "Foundation", "-o", binary], { input: source, timeout: 60_000 });
    return execFileSync(binary, { encoding: "utf8", timeout: 60_000 }).trim();
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
}

const patch = read("engine/patches/chromium-mac-window-order-only-when-used.patch");
const side = (sign) => patch.slice(patch.indexOf("\n--- a/")).split("\n").filter((line) => /^[-+ ]/.test(line) && !/^(\+\+\+|---) /.test(line) && [sign, " "].includes(line[0])).map((line) => line.slice(1)).join("\n");
const list = (sign) => side(sign).match(/  (?:NSApplication\* application = [^]+?\n  )?NSArray<NSWindow\*>\* windowsFromFrontToBack =[^;]+;/)[0];

const pass = (list) => `
#import <Foundation/Foundation.h>
#include <initializer_list>
@interface NSWindow : NSObject
@end
@implementation NSWindow
@end
static int asked;
@interface NSApplication : NSObject
@property NSMutableArray* windows;
+ (NSApplication*)sharedApplication;
- (NSArray*)orderedWindows;
@end
@implementation NSApplication
+ (NSApplication*)sharedApplication { static NSApplication* one = [NSApplication new]; return one; }
- (NSArray*)orderedWindows { asked++; return self.windows.reverseObjectEnumerator.allObjects; }
@end
@interface Checker : NSObject
@property BOOL isManualOcclusionDetectionEnabled;
@end
@implementation Checker
- (NSArray*)list {
${list}
  [NSApplication.sharedApplication.windows removeAllObjects];
  return windowsFromFrontToBack;
}
@end
int main() {
  for (BOOL enabled : {NO, YES}) {
    NSWindow *back = [NSWindow new], *front = [NSWindow new];
    NSApplication.sharedApplication.windows = [@[ back, front ] mutableCopy];
    Checker* checker = [Checker new];
    checker.isManualOcclusionDetectionEnabled = enabled;
    asked = 0;
    NSArray* list = [checker list];
    printf("%d %lu %d ", asked, list.count, list.firstObject == front);
  }
}
`;

test("the check for covered windows asks for their order only when Chromium's own calculation uses it", macOnly, () => {
  assert.equal(run(pass(list("+"))), "0 2 0 1 2 1", "questions, windows and whether the front one is first, without the calculation and with it");
  assert.equal(run(pass(list("-"))), "1 2 1 1 2 1", "Chromium asks every time");
});

const page = read("engine/ardiacore/src/ardia/core/ac_windowless_page.mm");
const front = page.match(/bool ShowsPages\(WindowHost\* host\) \{[^]+?\n\}\n\nWindowHost\* FrontWindowShowingPages\(\) \{[^]+?\n\}\n/)[0];
const always = front.replace(/  WindowHost\* only = nullptr;[^]+?  if \(!several\) \{\n    return only;\n  \}\n/, "");

const windows = (front) => `
#import <Foundation/Foundation.h>
#include <algorithm>
#include <vector>
@interface NSWindow : NSObject
@property BOOL visible;
@end
@implementation NSWindow
@end
static int asked;
static NSArray<NSWindow*>* order;
@interface Application : NSObject
@property(readonly) NSArray<NSWindow*>* orderedWindows;
@end
@implementation Application
- (NSArray<NSWindow*>*)orderedWindows { asked++; return order; }
@end
static Application* NSApp = [Application new];
struct WindowHost {
  NSWindow* __strong window;
  bool is_internal, is_automation;
  bool internal() const { return is_internal; }
  bool automation() const { return is_automation; }
  NSWindow* ns_window() const { return window; }
  static std::vector<WindowHost*> all;
  static const std::vector<WindowHost*>& All() { return all; }
  static WindowHost* ForNSWindow(NSWindow* window) {
    for (WindowHost* host : all) if (host->window == window) return host;
    return nullptr;
  }
};
std::vector<WindowHost*> WindowHost::all;
${front}
int main() {
  int cases = 0, wrong = 0, needless = 0, silent = 0, partial = 0, misplaced = 0;
  for (int count = 0; count <= 4; count++) {
    int kinds = 1;
    for (int i = 0; i < count; i++) kinds *= 4;
    for (int kind = 0; kind < kinds; kind++) @autoreleasepool {
      std::vector<WindowHost> hosts(count);
      WindowHost::all.clear();
      std::vector<int> places;
      int showing = 0;
      for (int i = 0, left = kind; i < count; i++, left /= 4) {
        hosts[i] = {[NSWindow new], left % 4 == 1, left % 4 == 2};
        hosts[i].window.visible = left % 4 != 3;
        showing += left % 4 == 0;
        WindowHost::all.push_back(&hosts[i]);
        places.push_back(i);
      }
      do {
        NSMutableArray* now = [NSMutableArray arrayWithObject:[NSWindow new]];
        WindowHost* expected = nullptr;
        for (int place : places) {
          [now addObject:hosts[place].window];
          if (!expected && ShowsPages(&hosts[place])) expected = &hosts[place];
        }
        order = now;
        asked = 0;
        cases++;
        wrong += FrontWindowShowingPages() != expected;
        needless += showing < 2 && asked;
        silent += showing > 1 && !asked;
        for (int left_out = 1; left_out < 1 << count; left_out++) {
          NSMutableArray* some = [NSMutableArray new];
          WindowHost* first = nullptr;
          for (int place : places) {
            if (showing == 1 && ShowsPages(&hosts[place])) first = &hosts[place];
            if (left_out >> place & 1) continue;
            [some addObject:hosts[place].window];
            if (!first && ShowsPages(&hosts[place])) first = &hosts[place];
          }
          order = some;
          partial++;
          misplaced += FrontWindowShowingPages() != first;
        }
      } while (std::next_permutation(places.begin(), places.end()));
    }
  }
  printf("%d %d %d %d %d %d", cases, wrong, needless, silent, partial, misplaced);
}
`;

test("a page without a window finds the front window, and asks for the order only when several show pages", macOnly, () => {
  assert.notEqual(always, front);
  const [cases, wrong, needless, silent, partial, misplaced] = run(windows(front)).split(" ").map(Number);
  assert.deepEqual({ cases, wrong, needless, silent }, { cases: 6565, wrong: 0, needless: 0, silent: 0 });
  assert.ok(partial > cases);
  assert.equal(misplaced, 0, "windows missing from the order: a single window is still found, and with several the first one listed");
  assert.match(run(windows(always)), /^6565 0 [1-9]\d* 0 /, "asking every time finds the same windows");
});
