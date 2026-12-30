import assert from "node:assert/strict";
import { test } from "node:test";
import { maskLiterals, production, read, rustFns, ui } from "../../../scripts/lib/gpui-source.mjs";

const body = (path, name) => {
  const fn = rustFns(maskLiterals(production(read(path)))).find((item) => item.name === name);
  assert.ok(fn, name);
  return fn.body;
};

test("visible profile slides use material motion and respect Reduce Motion", () => {
  const profileSwitch = body(`${ui}/window/browser_window.rs`, "apply_store");
  const slide = body(`${ui}/window/browser_window/store_draw.rs`, "follow_profile");
  assert.match(slide, /layout\.sidebar\.is_some\(\) \|\| layout\.peek\.is_some\(\)[\s\S]*?pager\.follow\(profile, to, now, slide\)/);
  assert.match(profileSwitch, /self\.follow_profile\([^;]+\)\s*\{\s*window\.begin_material_motion\(\)/, "visible profile slides must start gesture presentation even without a scroll event");
  assert.match(body(`${ui}/sidebar/footer.rs`, "page_to_profile"), /pager\.page_to\([^;]+!cx\.reduce_motion\(\)\)/);
});

test("a macOS slide borrows only the size and format of a current chrome surface", () => {
  const mac = "third_party/gpui/gpui_macos/src/window";
  const metal = "third_party/gpui/gpui_apple/src/metal_renderer.rs";
  const present = body(`${mac}.rs`, "present_and_place");
  assert.match(body(metal, "draw"), /FrameTarget::Chrome\(_\)\s+if chrome && !self\.parked && ChromeImage::fits_layer\(&texture, &layer\) =>\s*\{\s*None\s*\}\s*FrameTarget::Chrome\(_\) => return None,[\s\S]*?if chrome \{\s*texture = self\s*\.chrome_surfaces\s*\.target\(/, "a displayed texture only supplies current geometry for a fresh render target");
  assert.match(body(`${mac}/frame_drawable.rs`, "immediate"), /!live\s*&& state\.pending_drawable_size\.is_none\(\)\s*&& !state\.drawable_parking\.is_parked\(\)[\s\S]*?chrome_frame_target\(\)/, "resizes and parked windows need a fresh drawable");
  assert.match(present, /if this\.in_frame_callback && present\.observable_drawable\(\)\.is_some\(\) \{\s*native_view_layout\.deferred_gesture = frames\.deferred_gesture\(\)/, "an IOSurface has no drawable timestamp and must keep its draw slot after handoff");
});
