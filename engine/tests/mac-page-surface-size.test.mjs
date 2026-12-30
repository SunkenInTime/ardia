import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

const original = `  if (_inSetFrame)
    return;

  NSRect viewBoundsInView = [self bounds];
  NSWindow* enclosingWindow = [self window];
  if (!enclosingWindow) {
    _host->OnBoundsInWindowChanged(gfx::Rect(viewBoundsInView), false);
    return;
  }

  NSRect viewBoundsInWindow = [self convertRect:viewBoundsInView toView:nil];
  gfx::Rect gfxViewBoundsInWindow(viewBoundsInWindow);
  gfxViewBoundsInWindow.set_y(NSHeight([enclosingWindow frame]) -
                              NSMaxY(viewBoundsInWindow));
  _host->OnBoundsInWindowChanged(gfxViewBoundsInWindow, true);
}
`;

const program = (method) => `
#import <AppKit/AppKit.h>
#include <cmath>
namespace base {
int ClampCeil(double n) { return std::ceil(n); }
}
namespace gfx {
struct Rect {
  int x, y, width, height;
  explicit Rect(CGRect r) : x(r.origin.x), y(r.origin.y), width(r.size.width), height(r.size.height) {}
  void set_width(int n) { width = n; }
  void set_height(int n) { height = n; }
  void set_y(int n) { y = n; }
};
}
struct Host {
  gfx::Rect size{CGRectZero};
  bool attached = false;
  void OnBoundsInWindowChanged(gfx::Rect updated, bool inWindow) {
    size = updated;
    attached = inWindow;
  }
};
@interface Page : NSObject {
 @public
  Host* _host;
  BOOL _inSetFrame;
}
@property NSRect bounds;
@property BOOL attached;
@end
@implementation Page
- (NSWindow*)window { return self.attached ? (NSWindow*)self : nil; }
- (NSRect)frame { return NSMakeRect(0, 0, 1512, 982); }
- (NSRect)convertRect:(NSRect)r toView:(NSView*)view { return NSOffsetRect(r, 3.5, 5.5); }
- (void)sendViewBoundsInWindowToHost {
${method}
@end
int main() {
  Host host;
  Page* page = [Page new];
  page->_host = &host;
  for (int attached = 0; attached <= 1; ++attached) {
    page.attached = attached;
    for (int w = 2997; w <= 3024; ++w) {
      for (int h = 1921; h <= 1964; ++h) {
        page.bounds = NSMakeRect(0, 0, w / 2., h / 2.);
        [page sendViewBoundsInWindowToHost];
        auto r = host.size;
        if (host.attached != attached || r.x != (attached ? 3 : 0) ||
            r.y != (attached ? int(982 - 5.5 - h / 2.) : 0) ||
            r.width != (w + 1) / 2 || r.height != (h + 1) / 2) {
          printf("%d x %d pixels, attached=%d, got %d x %d pixels", w, h, attached, r.width * 2, r.height * 2);
          return 0;
        }
      }
    }
  }
}
`;

test("the Mac page surface covers every Retina pixel through full-screen resizes", { skip: process.platform !== "darwin" && "macOS only" }, () => {
  const dir = mkdtempSync(join(tmpdir(), "ardia-page-size-"));
  try {
    const source = join(dir, "view.mm");
    const binary = join(dir, "size");
    writeFileSync(source, original);
    const name = "chromium-mac-page-surface-size.patch";
    const read = (file) => readFileSync(new URL(`../patches/${file}`, import.meta.url), "utf8");
    if (read("series").split("\n").includes(`chromium ${name} mac`)) {
      execFileSync("patch", ["-s", "-F0", source], { input: read(name), cwd: dir });
    }
    execFileSync("clang++", ["-std=c++20", "-fobjc-arc", "-x", "objective-c++", "-", "-framework", "AppKit", "-o", binary], {
      input: program(readFileSync(source, "utf8")),
    });
    assert.equal(execFileSync(binary, { encoding: "utf8" }), "");
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
