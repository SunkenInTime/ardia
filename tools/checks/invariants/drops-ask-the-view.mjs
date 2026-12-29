import assert from "node:assert/strict";
import { test } from "node:test";
import { files, production, read } from "../../../scripts/lib/gpui-source.mjs";

const unasked = (code) => [
  ...code.matchAll(/\bhandle_input\(\s*PlatformInput::FileDrop\(\s*FileDropEvent::(?:Entered|ItemsEntered|Submit)\b/g),
  ...code.matchAll(/^[ \t]*\w+\(\s*PlatformInput::FileDrop\(\s*\w+\s*\)\s*\)/gm),
].map((match) => match[0].trim());

test("a system tells the other app what the view answered about a drop (#18757)", () => {
  const sources = files("third_party/gpui", (path) => path.endsWith(".rs") && !path.endsWith("/tests.rs") && !path.startsWith("third_party/gpui/gpui/")).map((path) => [path, production(read(path))]);
  const systems = sources.filter(([, code]) => /FileDropEvent::Submit\s*\{/.test(code));
  assert.ok(systems.length >= 4, "Windows, macOS, X11 and Wayland send drops");
  for (const [path, code] of sources) assert.deepEqual(unasked(code), [], `${path} sends a drag and throws the answer away`);
  const senders = sources.flatMap(([path, code]) => [...code.matchAll(/((?:#\[[^\]]*\]\s*)*)(?:pub(?:\([^)]*\))?\s+)?fn (takes_file_drop|handle_drag_drop|send_file_drop_event)\b/g)].map(([, attributes, name]) => [`${path} ${name}`, attributes.includes("#[must_use]")]));
  assert.equal(senders.length, 4);
  assert.deepEqual(senders.filter(([, kept]) => !kept), [], "the answer is #[must_use]");
});

test("the check for unasked views sees each way to throw the answer away", () => {
  for (const code of [
    "window.handle_input(PlatformInput::FileDrop(FileDropEvent::Submit { position }));",
    "window\n    .handle_input(PlatformInput::FileDrop(FileDropEvent::Entered { position, paths }));",
    "    func(PlatformInput::FileDrop(event));",
  ]) assert.equal(unasked(code).length, 1, code);
  for (const code of [
    "let result = func(PlatformInput::FileDrop(event));",
    "window.handle_input(PlatformInput::FileDrop(FileDropEvent::Exited {}));",
    "window.takes_file_drop(FileDropEvent::Submit { position })",
  ]) assert.deepEqual(unasked(code), [], code);
});
