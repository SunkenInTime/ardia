import assert from "node:assert/strict";
import { test } from "node:test";
import { read, withoutComments } from "../../../scripts/lib/gpui-source.mjs";

test("a Wayland frame that resizes a page is shown only with the page's own frame at that size", () => {
  const window = "third_party/gpui/gpui_linux/src/linux/wayland/window.rs";
  const source = withoutComments(read(window));
  const draw = source.match(/fn draw\(&self, scene: &Scene\) -> bool \{[\s\S]*?\n    \}\n/)?.[0] ?? "";
  const held = draw.indexOf("renderer.keep_prepared(frame);");
  assert.match(draw, /!state\.interactive_resize && native_views\.hold_pages\(&pages, drawn_at\)\.is_some\(\)/, `${window}: draw asks every shown page whether its size changed`);
  assert.ok(held > 0 && held < draw.indexOf("let drew = present_frame("), `${window}: a frame that resizes a page is rendered and kept before draw can present it`);
  assert.doesNotMatch(draw.slice(0, held), /present_rendered|stage_native_views/, `${window}: nothing moves a page before its held frame is presented`);
  const present = source.match(/fn present_held_frame\(&self\) \{[\s\S]*?\n    \}\n/)?.[0] ?? "";
  assert.match(present, /held_frame_step\([\s\S]*HeldFrameStep::Wait[\s\S]*return;[\s\S]*stage_native_views\([\s\S]*renderer\.present_rendered\(frame\);\s*self\.native_views\.after_commit\(\);/, `${window}: pages move right before the held frame's commit, once held_frame_step lets it go`);
  assert.match(present, /\.filter\(\|held\| self\.native_views\.hosts_every\(&held\.pages\)\);[\s\S]*held_frame_step\(/, `${window}: a held frame whose page went away is drawn again, so its cut-out never shows the desktop`);
  assert.match(source, /fn native_view_placements_shown\(&self\) -> bool \{\s*self\.borrow\(\)\s*\.window_frame\s*\.placements_shown\(self\.0\.native_views\.placements_shown\(\)\)/, `${window}: settling a leaving page checks both the window and its page callbacks`);
  assert.match(draw.slice(held), /state\.window_frame = WindowFrame::held\([\s\S]*?return true;/, `${window}: accepting a prepared frame keeps the old layout alive`);
  assert.equal(source.match(/state\.window_frame = WindowFrame::Committed;/g)?.length, 2, `${window}: invalidation must not release a leaving page`);
  for (const path of [present, draw]) {
    assert.match(path, /if renderer\.device_lost\(\) \{[^{}]*return(?: false)?;\s*\}[\s\S]*?state\.window_frame = WindowFrame::Committed;\s*state\.presentation = PresentationState::Presented;/, `${window}: only successful presentation releases the layout`);
  }
  assert.match(source, /FrameLoop::Holding => \{\s*self\.frame_hold\.wanted\.set\(true\);\s*self\.frame_ping\.ping\(\);/, `${window}: a redraw request looks at a held frame again, so one whose timer ran out while the window was suspended is shown once it is back`);
  assert.match(source, /fn keep_pointer\(&self, keep: bool\) \{[\s\S]*?if !state\.window_frame\.is_held\(\) \{\s*state\.surface\.commit\(\);\s*\}\s*\}/, `${window}: a press or release during a hold leaves its input region to the held frame, so the page's new size never shows without its frame`);
});
