import assert from "node:assert/strict";
import { test } from "node:test";
import { functionBody, read } from "../../../scripts/lib/gpui-source.mjs";

const linux = "third_party/gpui/gpui_linux/src/linux";

test("Open File takes its portal parent and its one-dialog limit from the requesting window (#18968)", () => {
  const effect = read("crates/app/src/shell/effects.rs").split("ShellEffect::ChooseFilesToOpen")[1].split("let coordinator")[0];
  assert.match(effect, /ask\s*\.window\(\)[^;]*gpui_window\(window\)/);
  assert.match(effect, /prompt_for_paths_in\(\s*parent,/);
  assert.match(functionBody(read(linux + "/platform.rs"), "prompt_for_paths_in"), /open_picker\(parent\)/);
  for (const backend of ["wayland", "x11"]) {
    const open = functionBody(read(linux + "/" + backend + "/client.rs"), "open_picker");
    assert.match(open, /Some\(parent\) => [^;]*handle\(\) == parent/);
    assert.match(open, /window\.pickers\.open\(\)/);
    assert.match(open, backend === "wayland" ? /window\.surface\(\)/ : /window\.x_window/);
  }
});

test("a failed subscription prevents both open and save from sending an unwatched request (#18968)", () => {
  const platform = read(linux + "/platform.rs");
  for (const method of ["OpenFile", "SaveFile"]) {
    assert.match(platform, new RegExp('file_dialog::choose\\(\\s*"' + method + '"'));
  }
  const choose = functionBody(read(linux + "/file_dialog.rs"), "choose_on");
  const setup = choose.split(".call_method(")[0];
  assert.match(setup, /receive_name_owner_changed_with_args\([^;]+\.await\?/);
  assert.match(setup, /MessageStream::for_match_rule\([^;]+\.await\?/);
  assert.match(choose, /\.call_method\([\s\S]*?\.sender\(\)/);
});
