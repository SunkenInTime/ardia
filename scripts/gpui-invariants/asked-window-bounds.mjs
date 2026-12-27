import assert from "node:assert/strict";
import { test } from "node:test";
import { functionBody, read } from "../lib/gpui-source.mjs";

test("a window an extension asks for is never smaller than Ardia's smallest, and keeps its top edge (#18040)", () => {
  const constant = (path, name) => Number(read(path).match(new RegExp(`pub const ${name}: f32 = ([\\d.]+);`))[1]);
  const width = constant("crates/ardia-theme/src/layout.rs", "MIN_WINDOW_WIDTH");
  const height = constant("crates/ardia-ui/src/window/mod.rs", "MIN_HEIGHT");
  const bridge = read("crates/ardia-engine/src/macos/bridge.mm");
  assert.ok(bridge.includes(`const CGFloat height = MAX(NSHeight(asked), ${height});`), "the smallest height is MIN_HEIGHT");
  assert.ok(bridge.includes(`return NSMakeRect(NSMinX(asked), NSMaxY(asked) - height, MAX(NSWidth(asked), ${width}), height);`), "the smallest width is MIN_WINDOW_WIDTH, and a taller window grows downwards");
  const adopt = functionBody(read("crates/ardia-app/src/events_pump.rs"), "adopt_engine_window");
  assert.match(adopt, /self\.place_engine_made_window\(&state_window, kind, window, frame\);\s*self\.open_gpui_window\(/, "a window nobody gave a place gets Ardia's before it shows");
});

const seams = "engine/ardiacore/src/ardia/core/ac_seams.mm";
const bridgePath = "crates/ardia-engine/src/macos/bridge.mm";
const patchPath = "engine/patches/chromium-extension-window-asked-bounds.patch";
const pump = "crates/ardia-app/src/events_pump.rs";
const steps = [
  [patchPath, "leaves the bounds empty when the extension gave none", /^\+\s+create_params\.initial_bounds = gfx::Rect\(\);$/m],
  [seams, "reads the bounds Chromium was asked for", /const gfx::Rect& asked = init->create_params\(\)\.initial_bounds;\s*return asked\.IsEmpty\(\) \? NSZeroRect : gfx::ScreenRectToNSRect\(asked\);/],
  [seams, "hands them to the app", /engineWindowForNewBrowserOfProfile:[^;]*\bframe:AskedFrame\(browser\)\];/],
  [bridgePath, "asks for a window of its own", /gHost\.new_window\(gHost\.context, profileId, type\.UTF8String \?: "", !NSIsEmptyRect\(frame\)\)/],
  [bridgePath, "gives the window that frame", /if \(!NSIsEmptyRect\(frame\)\) \{\s*const NSRect asked = AtLeastSmallest\(frame\);\s*\[window\.window setFrame:asked display:NO\];/],
  [bridgePath, "tells the app about it", /made\[@"frame"\] = @\{@"x" : @\(asked\.origin\.x\), @"y" : @\(asked\.origin\.y\), @"width" : @\(asked\.size\.width\), @"height" : @\(asked\.size\.height\)\};\s*\}\s*Emit\(made\);/],
  [pump, "adopts the window with it", /=> self\.adopt_engine_window\(window, profile, kind, frame\),/],
];
const missing = (source) => steps.filter(([path, , step]) => !step.test(source(path))).map(([path, what]) => `${path} ${what}`);

test("the size and place an extension asks for reach the app's window (#18040)", () => {
  assert.deepEqual(missing(read), []);
});

test("a dropped size and place is noticed at every step (#18040)", () => {
  const faults = [
    [patchPath, "gfx::Rect();", "window_bounds;"],
    [seams, "init->create_params().initial_bounds;", "gfx::Rect();"],
    [seams, "frame:AskedFrame(browser)", "frame:NSZeroRect"],
    [bridgePath, "!NSIsEmptyRect(frame)) : 0", "false) : 0"],
    [bridgePath, "[window.window setFrame:asked display:NO];", ""],
    [bridgePath, 'made[@"frame"] =', "id unused ="],
    [pump, "adopt_engine_window(window, profile, kind, frame)", "adopt_engine_window(window, profile, kind, None)"],
  ];
  assert.equal(faults.length, steps.length);
  faults.forEach(([path, from, to], at) => {
    assert.ok(read(path).includes(from), `${path} has ${from}`);
    assert.deepEqual(missing((asked) => (asked === path ? read(path).replace(from, to) : read(asked))), [`${path} ${steps[at][1]}`]);
  });
});
