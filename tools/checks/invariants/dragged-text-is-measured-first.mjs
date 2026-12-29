import assert from "node:assert/strict";
import { test } from "node:test";
import { files, production, read } from "../../../scripts/lib/gpui-source.mjs";

const readers = {
  "third_party/gpui/gpui_linux/src/linux/external_drop.rs": {
    decodes: /\.decode\(|str::from_utf8\(/g,
    measured: /if !ExternalItems::fits\(bytes\.len\(\)\) \{\s*log::warn!\([^)]*\);\s*return;\s*\}\s*self\.decode\(kind, bytes\)/,
    places: 2,
  },
  "third_party/gpui/gpui_macos/src/window/external_drop.rs": {
    decodes: /stringForType/g,
    measured: /if data\.is_some_and\(\|data\| !ExternalItems::fits\(already \+ data\.length\(\)\)\) \{\s*return None;\s*\}\s*unsafe \{ msg_send!\[source, stringForType: kind\] \}/,
  },
  "third_party/gpui/gpui_windows/src/external_drop.rs": {
    decodes: /\bdecode\(/g,
    measured: /if !ExternalItems::fits\(bytes\.len\(\)\) \{\s*return Err\(TooBig\);\s*\}\s*Ok\(Some\(decode\(bytes\)\)\)/,
  },
};

const problem = (code, { decodes, measured, places = 1 }) =>
  !measured.test(code) ? "measures nothing before it decodes" : (code.match(decodes) ?? []).length !== places ? "decodes in a second place" : null;

test("a system measures what another program drags in before it decodes it (#18756)", () => {
  const found = files("third_party/gpui", (path) => path.endsWith(".rs") && !path.endsWith("/tests.rs"))
    .filter((path) => !path.startsWith("third_party/gpui/gpui/"))
    .filter((path) => /ExternalItems::from_drag\(|ExternalItems\s*\{/.test(production(read(path))));
  assert.deepEqual(found, Object.keys(readers), "a new reader of dragged text asks ExternalItems::fits about the raw size, then decodes in that one place, and is listed here");
  for (const [path, rule] of Object.entries(readers)) assert.equal(problem(production(read(path)), rule), null, path);
});

test("a reader that decodes first, or doesn't measure, is refused", () => {
  const [linux, mac, windows] = Object.entries(readers).map(([path, rule]) => [production(read(path)), rule]);
  const refused = ([code, rule], from, to) => {
    assert.ok(code.includes(from), from);
    assert.ok(problem(code.replace(from, to), rule), to);
  };
  refused(windows, "if !ExternalItems::fits(bytes.len()) {", "let early = decode(bytes);\n        if !ExternalItems::fits(bytes.len()) {");
  refused(windows, "!ExternalItems::fits(bytes.len())", "false");
  refused(mac, "let data: Option<Retained<NSData>>", "let _: *mut NSString = unsafe { msg_send![source, stringForType: kind] };\n    let data: Option<Retained<NSData>>");
  refused(mac, "!ExternalItems::fits(already + data.length())", "false");
  refused(linux, "if !ExternalItems::fits(bytes.len()) {", "self.decode(kind, bytes);\n        if !ExternalItems::fits(bytes.len()) {");
  refused(linux, "!ExternalItems::fits(bytes.len())", "false");
});
