import assert from "node:assert/strict";
import { test } from "node:test";
import { files, production, read } from "../../../scripts/lib/gpui-source.mjs";

test("a system that takes drags takes files, links and text (#18683, #18699)", () => {
  const sources = files("third_party/gpui", (path) => path.endsWith(".rs") && !path.endsWith("/tests.rs")).map((path) => [path.split("/")[2], production(read(path))]);
  const sending = (event) => [...new Set(sources.filter(([crate, code]) => crate !== "gpui" && new RegExp(`FileDropEvent::${event}\\s*\\{`).test(code)).map(([crate]) => crate))].sort();
  const takesDrags = sending("Pending");
  assert.deepEqual(sending("Entered"), takesDrags);
  assert.deepEqual(sending("ItemsEntered"), takesDrags, "read links and text from the drag and send FileDropEvent::ItemsEntered");
});

const TAKES = /get_property\(\s*false,[\s\S]*if reply\.type_ == atoms\.INCR \{[^}]*return None;\s*\}[\s\S]*delete_property\(/;

const wakesASender = (code) => {
  const taking = code.match(/fn xdnd_take_data\([\s\S]*?\n\}/)?.[0] ?? "";
  return !TAKES.test(taking) || (taking.match(/delete_property\(/g) ?? []).length !== 1;
};

test("X11 never deletes the marker of a drag that comes in pieces, because that tells the program to start sending", () => {
  const code = production(read("third_party/gpui/gpui_linux/src/linux/x11/client.rs"));
  assert.equal(wakesASender(code), false);
  const at = code.indexOf("fn xdnd_take_data(");
  for (const [from, to] of [[/get_property\(\s*false,/, "get_property(true,"], [/if reply\.type_ == atoms\.INCR \{/, "xcb_connection.delete_property(event.requestor, event.property);\n    $&"]]) {
    assert.match(code.slice(at), from);
    assert.ok(wakesASender(code.slice(0, at) + code.slice(at).replace(from, to)), String(from));
  }
});

const linux = "third_party/gpui/gpui_linux/src/linux";

const matchesItsDrag = (code) => {
  const answers = ["XdndLeave", "XdndPosition", "XdndDrop"].map((kind) => code.split(`event.type_ == state.atoms.${kind} {`)[1]?.split("} else if ")[0].split("Event::SelectionNotify")[0] ?? "");
  return answers.every((body) => /Xdnd::of\(&mut state\.xdnd_state, atom, event\.window\)\?/.test(body) && !/xdnd_state\s*\.\s*(?:as_mut|take)\(/.test(body));
};

test("X11 moves, drops and leaves count only for the drag that sent them (#18950)", () => {
  const code = production(read(`${linux}/x11/client.rs`));
  assert.equal(matchesItsDrag(code), true);
  const [from, at] = ["Xdnd::of(&mut state.xdnd_state, atom, event.window)?.drop_here(", code.indexOf("state.atoms.XdndDrop {")];
  assert.ok(at > 0 && code.includes(from));
  assert.equal(matchesItsDrag(code.replace(from, "state.xdnd_state.as_mut()?.drop_here(")), false);
});

const PROPERTY_PER_REQUEST = /let property = xdnd_requests\.next_property\([\s\S]*\.convert_selection\(\s*window,\s*atoms\.XdndSelection,\s*target\(atoms\),\s*property,\s*time,?\s*\)[\s\S]*xdnd_requests\.sent\(/;

test("each request has an X11 property of its own, and a Wayland drag has one deadline with time for every type (#18950, #19039)", () => {
  const code = production(read(`${linux}/x11/client.rs`));
  const asking = code.match(/fn xdnd_go_on\([\s\S]*?\n\}/)?.[0] ?? "";
  assert.match(asking, PROPERTY_PER_REQUEST, "an answer to an earlier drag can't be told from one to this drag");
  assert.doesNotMatch(asking.replace(/\bproperty,(\s*time,?\s*\))/, "atoms.XDND_DATA,$1"), PROPERTY_PER_REQUEST);
  const answered = code.split("Event::SelectionNotify(event) =>")[1]?.split("Event::ReparentNotify")[0] ?? "";
  assert.match(answered, /let answered = xdnd_requests\.answered\(answer\)\?;[\s\S]*xdnd_requests\.read\(answered, answer, data\.is_some\(\)\);[\s\S]*\.takes\(request, /, "a name is free again only once its data was read");
  const drag = production(read(`${linux}/wayland/client.rs`));
  assert.match(drag, /let end = Instant::now\(\) \+ PIPE_READ_TIMEOUT;\s*while still_here\(\)/);
  assert.match(drag, /let until = end - reader\.time_kept_for_the_rest\(DROP_TYPE_TIME\);/);
  assert.match(drag, /read_fd_up_to\(\s*fd,\s*gpui::ExternalItems::MAX_BYTES,\s*until,?\s*\)/);
});

test("a dropped X11 drag never waits without a limit for a program that doesn't answer (#18950)", () => {
  const code = production(read(`${linux}/x11/client.rs`));
  const bodyOf = (name) => code.match(new RegExp(`fn ${name}\\([\\s\\S]*?\\n    \\}`))?.[0] ?? "";
  assert.match(bodyOf("settle_xdnd"), /\{\s*self\.limit_xdnd_wait\(\);/, "every way to go on with a drag limits the next wait");
  assert.match(bodyOf("limit_xdnd_wait"), /let limit = if wait\.last_chance \{\s*XDND_LAST_WAIT_AFTER_DROP\s*\} else \{\s*XDND_WAIT_AFTER_DROP\s*\};[\s\S]*background_executor\s*\.timer\(limit\)/, "in the packaged app Chromium runs the main loop, and a timer on GPUI's own loop doesn't wake it");
});
