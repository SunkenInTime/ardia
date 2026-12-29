import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import vm from "node:vm";

const scripts = readFileSync(new URL("../../crates/app/src/content_blocker/scripts.rs", import.meta.url), "utf8");
const data = readFileSync(new URL("../../crates/ui/src/settings/data.rs", import.meta.url), "utf8");

const rawString = (name) => {
  const found = new RegExp(`const ${name}: &str = r#"([\\s\\S]*?)"#;`).exec(scripts)?.[1];
  assert.ok(found, `scripts.rs has ${name}`);
  return found;
};

const CHANGED = /pub const USER_FILTERS_CHANGED: &str = "([^"]+)";/.exec(data)?.[1];
const LIMIT = 1 << 18;
const PATH = "user-filters";

function preludeHelpers(reloadMs) {
  const prelude = rawString("PRELUDE");
  const body = prelude.slice(0, prelude.indexOf("Promise.resolve().then(() => { if (location.origin"));
  return body
    .replace("%FAILING%", "false")
    .replace("%OFF%", '""')
    .replace("%ORIGIN%", '""')
    .replace("%LEFT%", "20000")
    .replace("%RELOAD%", String(reloadMs));
}

function extension({ content = "", selected = true, failReads = false, failWrites = false, failMarker = false, hangMarker = false, selection = "works", reloads = "quick" } = {}) {
  const storage = new Map(content === undefined ? [] : [[PATH, content]]);
  const calls = [];
  const runtime = { lastError: undefined };
  const answer = (callback, value, failed) => {
    runtime.lastError = failed ? { message: "IO error: database is locked" } : undefined;
    callback(failed ? undefined : value);
    runtime.lastError = undefined;
  };
  const local = {
    get: (key, callback) => answer(callback, storage.has(key) ? { [key]: storage.get(key) } : {}, failReads),
    set: (values, callback) => {
      if (hangMarker && "ardiaReloadPending" in values) return;
      const failed = (failWrites && PATH in values) || (failMarker && "ardiaReloadPending" in values);
      if (!failed) for (const [key, value] of Object.entries(values)) storage.set(key, value);
      answer(callback, undefined, failed);
    },
    remove: (key, callback) => {
      storage.delete(key);
      answer(callback, undefined, false);
    },
  };
  const swallowing = {
    get: (key) => new Promise((resolve) => local.get(key, (bin) => resolve(bin))),
    set: (values) => new Promise((resolve) => local.set(values, () => resolve())),
  };
  const µBlock = {
    userFiltersPath: PATH,
    selectedFilterLists: selected ? ["easylist", PATH] : ["easylist"],
    loadUserFilters: async () => {
      const bin = await swallowing.get(PATH);
      return { assetKey: PATH, content: bin instanceof Object && typeof bin[PATH] === "string" ? bin[PATH] : "" };
    },
    applyFilterListSelection: (details) => {
      calls.push(["select", JSON.stringify(details)]);
      if (selection === "throws") throw new Error("applyFilterListSelection: failed");
      if (selection === "works") µBlock.selectedFilterLists = [...µBlock.selectedFilterLists, ...details.toSelect];
    },
    saveUserFilters: async (text) => {
      calls.push(["save", text]);
      await swallowing.set({ [PATH]: text.trim() });
      return { assetKey: PATH, content: text.trim() };
    },
  };
  const messaging = {
    send: (channel, message) => {
      calls.push([message.what]);
      if (message.what !== "reloadAllFilters") return Promise.resolve({});
      if (reloads === "never") return new Promise(() => {});
      if (reloads === "reject") return Promise.reject(new Error("reloadAllFilters: failed"));
      return Promise.resolve({});
    },
  };
  const chrome = { storage: { local }, runtime, extension: { getBackgroundPage: () => ({ µBlock }) } };
  return { storage, calls, context: vm.createContext({ chrome, vAPI: { messaging }, self: { vAPI: { messaging } }, TextEncoder, setTimeout, clearTimeout, Promise, Error, Date, Math, JSON, console }) };
}

function run(blocker, expression, reloadMs = 4000) {
  const code = `{\n${preludeHelpers(reloadMs)}\nresumePendingReload();\n(() => { ${rawString("HIDING_RULES")} return ${expression}; })()\n}`;
  return vm.runInContext(code, blocker.context, { timeout: 5000 }).then(
    (value) => ({ value }),
    (error) => ({ error: error.message }),
  );
}

const fill = (body, args) => {
  let at = 0;
  const filled = body.replace(/%@/g, () => JSON.stringify(args[at++]));
  assert.equal(at, args.length);
  return filled;
};

const save = (blocker, expected, text, reloadMs) => run(blocker, fill(rawString("SAVE_USER_FILTERS"), [expected, text, CHANGED, LIMIT]), reloadMs);
const read = (blocker) => run(blocker, /pub const READ_USER_FILTERS: &str = "([^"]+)";/.exec(scripts)[1]);

test("Settings reads My filters, and a storage failure is an error, never an empty list", async () => {
  assert.deepEqual(await read(extension({ content: "news.com##div.ad" })), { value: "news.com##div.ad" });
  assert.deepEqual(await read(extension({ content: undefined })), { value: "" });
  assert.deepEqual(await read(extension({ content: "news.com##div.ad", failReads: true })), { error: "IO error: database is locked" });
});

test("My filters save over exactly what Settings read and ask the engines to reload", async () => {
  assert.ok(CHANGED, "data.rs names the changed message");
  const blocker = extension({ content: "news.com##div.ad\n||ads.example^" });
  const edited = "news.com##div.ad\n||ads.example^\ngumtree.com##+js(nostif, /isConnected.*offsetHeight/)";
  assert.deepEqual(await save(blocker, "news.com##div.ad\n||ads.example^\n", edited), { value: null });
  assert.equal(blocker.storage.get(PATH), edited);
  assert.deepEqual(blocker.calls.map(([kind]) => kind), ["save", "reloadAllFilters"]);
  assert.equal(blocker.storage.has("ardiaReloadPending"), false);
});

test("a storage read that fails never lets a save replace the filters", async () => {
  const blocker = extension({ content: "news.com##div.ad", failReads: true });
  const { error } = await save(blocker, "", "example.com##.banner");
  assert.equal(error, "IO error: database is locked");
  assert.equal(blocker.storage.get(PATH), "news.com##div.ad");
  assert.deepEqual(blocker.calls, []);
});

test("a storage write uBlock Origin swallows is reported, not claimed as saved", async () => {
  const blocker = extension({ content: "news.com##div.ad", failWrites: true });
  const { error } = await save(blocker, "news.com##div.ad", "news.com##div.ad\nexample.com##.banner");
  assert.equal(error, "user filters: not saved");
  assert.equal(blocker.storage.get(PATH), "news.com##div.ad");
  assert.ok(!blocker.calls.some(([kind]) => kind === "reloadAllFilters"));
});

test("a slow engine reload doesn't turn a stored save into a failure, and stays pending for the next call", async () => {
  const blocker = extension({ content: "news.com##div.ad", reloads: "never" });
  const started = Date.now();
  assert.deepEqual(await save(blocker, "news.com##div.ad", "news.com##div.ad\nexample.com##.banner", 50), { value: null });
  assert.ok(Date.now() - started < 2000, "the reply waits only for the bounded reload");
  assert.equal(blocker.storage.get(PATH), "news.com##div.ad\nexample.com##.banner");
  assert.ok(blocker.storage.has("ardiaReloadPending"), "resumePendingReload finishes it on the next call");
  const again = await save(blocker, "news.com##div.ad\nexample.com##.banner\n", "news.com##div.ad", 50);
  assert.deepEqual(again, { value: null }, "a retry after a slow reload is not a conflict");
});

test("once the filters are stored and read back, a reload that can't be asked for or fails at once still answers saved", async () => {
  for (const options of [{ failMarker: true }, { reloads: "reject" }]) {
    const blocker = extension({ content: "news.com##div.ad", ...options });
    const result = await save(blocker, "news.com##div.ad", "news.com##div.ad\nexample.com##.banner", 50);
    assert.deepEqual(result, { value: null }, JSON.stringify(options));
    assert.equal(blocker.storage.get(PATH), "news.com##div.ad\nexample.com##.banner");
    assert.ok(blocker.calls.some(([kind]) => kind === "reloadAllFilters"), `${JSON.stringify(options)}: a reload is still asked for`);
  }
});

test("a reload marker that never gets written can't hold a verified save past the bounded wait", async () => {
  const blocker = extension({ content: "news.com##div.ad", hangMarker: true });
  const started = Date.now();
  const result = await save(blocker, "news.com##div.ad", "news.com##div.ad\nexample.com##.banner", 50);
  assert.deepEqual(result, { value: null });
  assert.ok(Date.now() - started < 2000, "answered after the bounded wait");
  assert.equal(blocker.storage.get(PATH), "news.com##div.ad\nexample.com##.banner");
});

test("a save never reports success while My filters stay off", async () => {
  const thrown = extension({ selected: false, selection: "throws" });
  assert.deepEqual(await save(thrown, "", "example.com##.banner"), { error: "applyFilterListSelection: failed" });
  assert.ok(!thrown.calls.some(([kind]) => kind === "save"), "nothing is saved when the list can't be turned on");
  const ignored = extension({ selected: false, selection: "ignored" });
  assert.deepEqual(await save(ignored, "", "example.com##.banner"), { error: "user filters: still off" });
});

test("the size limit counts UTF-8 bytes, so accented rules can't double it", async () => {
  const fits = "é".repeat(LIMIT / 2);
  assert.deepEqual(await save(extension(), "", fits), { value: null });
  const over = "é".repeat(LIMIT / 2 + 1);
  assert.ok(over.length < LIMIT, "under the limit in UTF-16 code units");
  const blocker = extension();
  assert.deepEqual(await save(blocker, "", over), { error: "not filter text" });
  assert.deepEqual(blocker.calls, []);
});

test("My filters changed since Settings read them are left alone", async () => {
  const blocker = extension({ content: "news.com##div.ad\nexample.com##.hidden-meanwhile" });
  const { error } = await save(blocker, "news.com##div.ad", "news.com##div.ad\nexample.org##.banner");
  assert.equal(error, CHANGED);
  assert.deepEqual(blocker.calls, []);
  assert.equal(blocker.storage.get(PATH), "news.com##div.ad\nexample.com##.hidden-meanwhile");
});

test("a save turns My filters on when they were off", async () => {
  const blocker = extension({ selected: false });
  assert.deepEqual(await save(blocker, "", "example.com##.banner"), { value: null });
  assert.deepEqual(blocker.calls[0], ["select", JSON.stringify({ toSelect: [PATH], merge: true })]);
});

test("text that isn't a string or is too long never reaches uBlock Origin", async () => {
  for (const text of [null, 3, "a".repeat(LIMIT + 1)]) {
    const blocker = extension();
    const { error } = await save(blocker, "", text);
    assert.equal(error, "not filter text");
    assert.deepEqual(blocker.calls, []);
  }
});

test("the editor's limit matches the one the save script is given", () => {
  assert.match(data, /pub const USER_FILTERS_LIMIT: usize = 1 << 18;/);
});
