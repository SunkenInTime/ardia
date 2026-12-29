import assert from "node:assert/strict";
import { test } from "node:test";
import { read, withoutComments } from "../../../scripts/lib/gpui-source.mjs";

test("a page's pointer lock, a drag from the window and a held frame never undo each other on Wayland (#12637)", () => {
  const folder = "third_party/gpui/gpui_linux/src/linux/wayland";
  const window = withoutComments(read(`${folder}/window.rs`));
  const views = withoutComments(read(`${folder}/native_views.rs`));
  const fn = (source, name) => source.match(new RegExp(`\n( *)(?:pub\\(crate\\) )?fn ${name}\\([\\s\\S]*?\n\\1\\}\n`))?.[0] ?? "";
  assert.match(fn(window, "apply_page_input"), /self\.page_input\.taken = self\.page_input\.keeps_pointer \|\| pointer_locked;\s*apply_input_region\([^;]*\.filter\(\|_\| !self\.page_input\.taken\),?\s*\);/, "ending a drag keeps a pointer lock's input, and ending a lock keeps a drag's");
  assert.match(fn(window, "keep_pointer"), /state\.apply_page_input\(self\.native_views\.is_pointer_locked\(\)\);/, "a press or release asks for the lock too");
  assert.match(fn(window, "stage_native_views"), /native_views\.place_pages\(pages\);\s*let taken = page_input\.keeps_pointer \|\| native_views\.is_pointer_locked\(\);[\s\S]*if staged\.is_some\(\) \|\| page_input\.taken != taken \{[\s\S]*\.filter\(\|_\| !taken\)/, "every presented frame, held or not, settles the input region for both");
  assert.equal([...window.matchAll(/&mut state\.page_input\b/g)].length, 2, "a frame drawn now and a held frame both stage the shared input state");
  assert.match(fn(views, "set_pointer_locked"), /if !self\.a_resized_page_waits_for_the_window\(\) \{\s*self\.parent\.commit\(\);\s*\}/, "a lock never commits the window while a resized page waits for its frame");
  assert.match(fn(views, "a_resized_page_waits_for_the_window"), /\.any\(\|attached\| attached\.resize\.synced\)/);
});
