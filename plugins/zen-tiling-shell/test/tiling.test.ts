import { test } from "node:test";
import assert from "node:assert/strict";

import {
  MAX_PANES,
  Shell,
  Store,
  actionFor,
  adopt,
  close,
  closeAt,
  columnsOf,
  focusAt,
  focusNext,
  focusPrevious,
  forget,
  run,
  seed,
  show,
  spare,
  split,
  storeFor,
  wire,
} from "../src/tiling.ts";
import type { Events, Host, TabLike } from "../src/tiling.ts";

type Listener<T> = (payload: T) => void;

function event<T>() {
  const listeners: Listener<T>[] = [];
  return {
    on: (listener: Listener<T>) => listeners.push(listener),
    fire: (payload: T) => listeners.forEach((listener) => listener(payload)),
  };
}

function fakeHost(ids: string[], first: string | null = ids[0] ?? null) {
  const tabs: TabLike[] = ids.map((id) => ({ id, windowId: "w1" }));
  tabs.push({ id: "elsewhere", windowId: "w2" });
  const opened: string[] = [];
  const activated: string[] = [];
  let active = first;
  const host: Host = {
    tabs: () => tabs,
    active: () => tabs.find((tab) => tab.id === active) ?? null,
    open: async (url: string, windowId: string) => {
      opened.push(url);
      const id = `new-${opened.length}`;
      tabs.push({ id, windowId });
      return id;
    },
    activate: async (tabId: string) => {
      activated.push(tabId);
      active = tabId;
    },
  };
  const select = (id: string) => {
    active = id;
  };
  const remove = (id: string) => {
    const at = tabs.findIndex((tab) => tab.id === id);
    if (at < 0) return;
    const [gone] = tabs.splice(at, 1);
    if (active === id) active = tabs.find((tab) => tab.windowId === gone.windowId)?.id ?? null;
  };
  return { host, tabs, opened, activated, select, remove };
}

function fakeEvents() {
  return {
    command: event<{ command: string }>(),
    opened: event<TabLike>(),
    updated: event<TabLike>(),
    closed: event<{ id: string }>(),
    activeChanged: event<TabLike | null>(),
  };
}

const settle = () => new Promise((done) => setTimeout(done, 0));

test("the shell starts with the active tab and the next one", () => {
  assert.deepEqual(seed("b", ["a", "b", "c"]), { panes: ["b", "a"], focus: 0 });
  assert.deepEqual(seed(null, ["a"]), { panes: ["a"], focus: 0 });
  assert.deepEqual(seed("a", ["a", "a", ""], 9).panes, ["a"]);
  assert.equal(seed("a", ["b", "c", "d", "e", "f"], 9).panes.length, MAX_PANES);
});

test("splitting adds the pane after the focused one and focuses it, up to four", () => {
  let tiling = { panes: ["a", "b"], focus: 0 };
  tiling = split(tiling, "c");
  assert.deepEqual(tiling, { panes: ["a", "c", "b"], focus: 1 });
  assert.equal(split(tiling, "a"), tiling, "a tab is shown once");
  tiling = split(tiling, "d");
  assert.equal(tiling.panes.length, MAX_PANES);
  assert.equal(split(tiling, "e"), tiling, "never more than four panes");
  assert.equal(spare({ panes: ["a"], focus: 0 }, ["a", "b"]), "b");
  assert.equal(spare({ panes: ["a"], focus: 0 }, ["a"]), null);
});

test("closing never leaves the shell without a pane and keeps focus in range", () => {
  const one = { panes: ["a"], focus: 0 };
  assert.equal(close(one), one);
  assert.deepEqual(close({ panes: ["a", "b", "c"], focus: 2 }), { panes: ["a", "b"], focus: 1 });
  assert.deepEqual(closeAt({ panes: ["a", "b", "c"], focus: 2 }, 0), { panes: ["b", "c"], focus: 1 });
  assert.deepEqual(closeAt({ panes: ["a", "b"], focus: 0 }, 5), { panes: ["a", "b"], focus: 0 });
  assert.deepEqual(closeAt({ panes: ["a", "b"], focus: 0 }, 0.5), { panes: ["a", "b"], focus: 0 });
});

test("focus moves both ways and wraps around", () => {
  const tiling = { panes: ["a", "b", "c"], focus: 0 };
  assert.equal(focusNext(tiling).focus, 1);
  assert.equal(focusPrevious(tiling).focus, 2);
  assert.equal(focusNext({ panes: ["a", "b", "c"], focus: 2 }).focus, 0);
  assert.equal(focusAt(tiling, 2).focus, 2);
  assert.equal(focusAt(tiling, 3), tiling);
  assert.equal(focusNext({ panes: [], focus: 0 }).focus, 0);
});

test("closed tabs leave their pane and an emptied shell reseeds from the window", () => {
  assert.deepEqual(forget({ panes: ["a", "b", "c"], focus: 2 }, "a"), { panes: ["b", "c"], focus: 1 });
  assert.deepEqual(adopt({ panes: ["gone"], focus: 0 }, ["x", "y"], "y"), { panes: ["y", "x"], focus: 0 });
  const kept = { panes: ["x", "y"], focus: 1 };
  assert.equal(adopt(kept, ["x", "y", "z"], "y"), kept);
  assert.equal(adopt(kept, ["x", "y", "z"], null), kept);
});

test("selecting a tab no pane shows puts it in the focused pane, and a shown one takes focus", () => {
  const tiling = { panes: ["a", "b"], focus: 1 };
  assert.deepEqual(adopt(tiling, ["a", "b", "c"], "c"), { panes: ["a", "c"], focus: 1 });
  assert.deepEqual(adopt(tiling, ["a", "b", "c"], "a"), { panes: ["a", "b"], focus: 0 });
  assert.deepEqual(show({ panes: [], focus: 0 }, "c"), { panes: ["c"], focus: 0 });
  assert.equal(show(tiling, "b"), tiling);
});

test("commands map to tiling actions", () => {
  assert.equal(actionFor("zen.split"), "split");
  assert.equal(actionFor("zen.focusPrevious"), "focusPrevious");
  assert.equal(actionFor("toString"), null);
  assert.equal(actionFor("other.command"), null);
});

test("columns hold one, two, three and four panes", () => {
  assert.deepEqual(columnsOf(0), []);
  assert.deepEqual(columnsOf(1), [[0]]);
  assert.deepEqual(columnsOf(2), [[0], [1]]);
  assert.deepEqual(columnsOf(3), [[0], [1, 2]]);
  assert.deepEqual(columnsOf(4), [[0, 2], [1, 3]]);
  assert.deepEqual(columnsOf(Number.NaN), []);
});

test("wiring once follows commands and tab events and opens a second tab when alone", async () => {
  const { host, tabs, opened, remove } = fakeHost(["a"]);
  const shell = new Shell();
  const fired = fakeEvents();
  const events: Events = fired;
  assert.equal(wire(shell, host, events), true);
  assert.equal(wire(shell, host, events), false, "a second wire is a no-op");
  await settle();
  const store = storeFor(shell, host, "w1");
  assert.deepEqual(opened, ["ardia://newtab"]);
  assert.deepEqual(store.state, { panes: ["a", "new-1"], focus: 1 });
  fired.command.fire({ command: "zen.focusNext" });
  assert.equal(store.state.focus, 0);
  tabs.push({ id: "c", windowId: "w1" });
  await run(store, host, "split");
  assert.deepEqual(store.state.panes, ["a", "c", "new-1"]);
  remove("c");
  fired.closed.fire({ id: "c" });
  assert.deepEqual(store.state.panes, ["a", "new-1"]);
  assert.ok(!store.state.panes.includes("elsewhere"), "a tab from another window never gets a pane");
});

test("selecting tab C in the sidebar while A and B are tiled shows C in the focused pane", async () => {
  const { host, select } = fakeHost(["a", "b", "c"]);
  const shell = new Shell();
  const fired = fakeEvents();
  wire(shell, host, fired);
  await settle();
  const store = storeFor(shell, host, "w1");
  assert.deepEqual(store.state, { panes: ["a", "b"], focus: 0 });
  select("c");
  fired.activeChanged.fire({ id: "c", windowId: "w1" });
  assert.deepEqual(store.state, { panes: ["c", "b"], focus: 0 });
  select("b");
  fired.activeChanged.fire({ id: "b", windowId: "w1" });
  assert.deepEqual(store.state, { panes: ["c", "b"], focus: 1 }, "a shown tab just takes focus");
});

test("moving pane focus activates that pane's tab so page commands follow it", async () => {
  const { host, activated } = fakeHost(["a", "b"]);
  const store = new Store("w1");
  store.set({ panes: ["a", "b"], focus: 0 });
  await run(store, host, "focusNext");
  await run(store, host, "focusPrevious");
  await run(store, host, "close");
  assert.deepEqual(activated, ["b", "a", "b"]);
  await run(store, host, "focusNext");
  assert.deepEqual(activated, ["b", "a", "b"], "a lone pane has nothing new to activate");
});

test("every browser window keeps its own panes and only its own tabs", async () => {
  const { host, tabs, select } = fakeHost(["a", "b"]);
  tabs.push({ id: "x", windowId: "w2" });
  const shell = new Shell();
  const fired = fakeEvents();
  wire(shell, host, fired);
  await settle();
  const first = storeFor(shell, host, "w1");
  const second = storeFor(shell, host, "w2");
  await settle();
  assert.notEqual(first, second);
  assert.deepEqual(first.state.panes, ["a", "b"]);
  assert.deepEqual(second.state.panes.sort(), ["elsewhere", "x"]);
  select("x");
  fired.activeChanged.fire({ id: "x", windowId: "w2" });
  fired.command.fire({ command: "zen.focusNext" });
  assert.deepEqual(first.state.panes, ["a", "b"], "the other window's layout is untouched");
  assert.ok(second.state.panes.every((id) => tabs.find((tab) => tab.id === id)?.windowId === "w2"));
  tabs.splice(0, tabs.length, ...tabs.filter((tab) => tab.windowId !== "w2"));
  fired.closed.fire({ id: "x" });
  assert.equal(shell.stores.has("w2"), false, "a closed window's layout is dropped");
  assert.equal(shell.stores.get("w1"), first);
});

test("pressing Split twice while a new tab is still opening opens only one tab", async () => {
  const { host, opened } = fakeHost(["a", "b"]);
  const store = new Store("w1");
  store.set({ panes: ["a", "b"], focus: 0 });
  await Promise.all([run(store, host, "split"), run(store, host, "split")]);
  assert.deepEqual(opened, ["ardia://newtab"]);
  assert.deepEqual(store.state.panes, ["a", "new-1", "b"]);
  assert.equal(store.opening, false);
});

test("a tiled tab moved to another window leaves no blank pane behind", async () => {
  const { host, tabs } = fakeHost(["a", "b", "c"]);
  const shell = new Shell();
  const fired = fakeEvents();
  wire(shell, host, fired);
  await settle();
  const first = storeFor(shell, host, "w1");
  const second = storeFor(shell, host, "w2");
  await settle();
  assert.deepEqual(first.state.panes, ["a", "b"]);
  const moved = tabs.find((tab) => tab.id === "b");
  assert.ok(moved);
  moved.windowId = "w2";
  fired.updated.fire({ id: "b", windowId: "w2" });
  assert.ok(!first.state.panes.includes("b"), "window A drops the moved tab at once");
  assert.ok(first.state.panes.length >= 1);
  assert.ok(first.state.panes.every((id) => tabs.find((tab) => tab.id === id)?.windowId === "w1"));
  assert.ok(second.state.panes.every((id) => tabs.find((tab) => tab.id === id)?.windowId === "w2"));
});

test("each window seeds from its own active tab, not the focused window's", () => {
  const { host, tabs } = fakeHost(["a", "b"], "a");
  tabs.push({ id: "x", windowId: "w2" }, { id: "y", windowId: "w2", active: true });
  const shell = new Shell();
  const second = storeFor(shell, host, "w2");
  assert.equal(host.active()?.windowId, "w1", "w1 is the focused window");
  assert.equal(second.state.panes[0], "y");
  assert.equal(second.state.focus, 0);
});

test("remounting a window's view replaces its listener instead of adding one", () => {
  const store = new Store("w1");
  const seen: number[] = [];
  for (let mount = 0; mount < 5; mount++) store.bindView(() => seen.push(mount));
  assert.equal(store.listenerCount(), 1);
  store.set({ panes: ["a"], focus: 0 });
  assert.deepEqual(seen, [4], "only the live view hears the change");
  const unbind = store.bindView(() => seen.push(9));
  unbind();
  assert.equal(store.listenerCount(), 0);
  store.set({ panes: ["b"], focus: 0 });
  assert.deepEqual(seen, [4]);
});
