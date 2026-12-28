import assert from "node:assert/strict";
import { test } from "node:test";
import { page } from "../crates/ardia-webkit/tests/form_edits.mjs";

const input = (type) => ({ tagName: "INPUT", type });
const fields = [
  ...["text", "email", "search", "password", "tel", "url", "number"].map(input),
  ...["date", "time", "month", "week", "datetime-local"].map(input),
  ...["checkbox", "radio", "range", "color", "file"].map(input),
  { tagName: "SELECT" },
  { tagName: "SELECT", multiple: true },
  { tagName: "TEXTAREA" },
];

for (const type of ["input", "change"]) {
  test(`a trusted ${type} alone protects every editable control without sending its value`, () => {
    for (const field of fields) {
      const { posted, send } = page();
      send("focus", field);
      send("click", field);
      send(type, field, { isTrusted: false });
      assert.deepEqual(posted, [], JSON.stringify(field));
      send(type, field);
      assert.deepEqual(posted, [["typed"]], JSON.stringify(field));
      send("input", field);
      send("change", field);
      assert.deepEqual(posted, [["typed"]], "one message per document");
    }
  });
}

test("script clicks can produce trusted input and change events on checkboxes and radios", async () => {
  for (const type of ["checkbox", "radio"]) {
    const field = input(type);
    const { posted, send } = page();
    send("click", field, { isTrusted: false });
    send("input", field);
    send("change", field);
    assert.deepEqual(posted, [], type);
    await Promise.resolve();
    send("input", field);
    assert.deepEqual(posted, [["typed"]], "later user edits still count");
  }
});

test("a script click inside a closed shadow root consumes only the matching input", async () => {
  for (const next of ["input", "click", "later"]) {
    const { posted, send } = page();
    const host = { tagName: "MY-SWITCH" };
    send("click", host, { isTrusted: false });
    if (next === "input") {
      send("input", host);
      assert.deepEqual(posted, [], "the scripted toggle is retargeted to the host");
    } else if (next === "click") {
      send("click", host);
    } else {
      await Promise.resolve();
    }
    send("input", host);
    assert.deepEqual(posted, [["typed"]], next);
  }
});

test("a script click cannot hide text edits or edits in another closed component", () => {
  for (const type of ["beforeinput", "input"]) {
    const { posted, send } = page();
    const host = { tagName: "DIV" };
    send("click", host, { isTrusted: false });
    send(type, host, { inputType: "insertText" });
    assert.deepEqual(posted, [["typed"]], type);
  }
  const { posted, send } = page();
  send("click", { tagName: "MY-SWITCH" }, { isTrusted: false });
  send("input", { tagName: "MY-SWITCH" });
  assert.deepEqual(posted, [["typed"]]);
});

test("a custom control forwarding a user gesture still protects the changed checkbox", () => {
  const { posted, send } = page(true);
  const field = input("checkbox");
  send("click", field, { isTrusted: false });
  send("input", field, { isTrusted: false });
  assert.deepEqual(posted, []);
  send("input", field);
  assert.deepEqual(posted, [["typed"]]);
});

test("a script click cannot suppress an edit on a different control", () => {
  const { posted, send } = page();
  send("click", input("checkbox"), { isTrusted: false });
  send("change", input("checkbox"));
  assert.deepEqual(posted, [["typed"]]);
});

test("buttons, hidden fields and unrelated changes leave the page eligible for sleep", () => {
  const { posted, send } = page();
  for (const field of ["hidden", "button", "submit", "reset", "image"].map(input)) {
    for (const type of ["beforeinput", "input", "change"]) send(type, field);
  }
  send("change", { tagName: "VIDEO" });
  assert.deepEqual(posted, []);
});

test("editable content and editors that cancel beforeinput still count", () => {
  for (const type of ["beforeinput", "input"]) {
    for (const field of [input("text"), { tagName: "DIV", isContentEditable: true }, { tagName: "MY-FIELD" }]) {
      const { posted, send } = page();
      send(type, field, { isTrusted: false });
      assert.deepEqual(posted, []);
      send(type, field, { composedPath: () => [] });
      assert.deepEqual(posted, [["typed"]]);
    }
  }
});

test("a control inside a component counts as itself", () => {
  const { posted, send } = page();
  const host = { tagName: "MY-SWITCH" };
  send("input", host, { composedPath: () => [input("button"), host] });
  assert.deepEqual(posted, []);
  send("input", host, { composedPath: () => [input("checkbox"), host] });
  assert.deepEqual(posted, [["typed"]]);
});

test("only a trusted page-cache restore after an edit replays it", () => {
  for (const edited of [false, true]) {
    for (const isTrusted of [false, true]) {
      for (const persisted of [false, true]) {
        const { posted, send } = page();
        send("pageshow", null, { isTrusted, persisted });
        assert.deepEqual(posted, []);
        send("change", input("file"), { isTrusted: edited });
        send("pageshow", null, { isTrusted, persisted });
        const expected = edited ? [["typed"]] : [];
        if (edited && isTrusted && persisted) expected.push(["typed"]);
        assert.deepEqual(posted, expected);
      }
    }
  }
});
