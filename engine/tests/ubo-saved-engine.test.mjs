import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import vm from "node:vm";

import { OfflineError, patchedUblock } from "../../scripts/lib/ublock-pinned.mjs";

const UBO_SCRIPT = new URL("../../crates/app/resources/ubo.sh", import.meta.url);
const KEYS = ["Main", "ExtFilteringEngine", "NetFilteringEngine"].map((part) => `selfie/staticArdia2${part}`);
const CHOSEN = ["user-filters", "easylist", "https://lists.example.com/own.txt"];
const plain = (value) => JSON.parse(JSON.stringify(value));

let built;

async function sources(t) {
  built ??= patchedUblock(UBO_SCRIPT).then(({ ext, remove }) => {
    const read = (name) => readFileSync(new URL(`js/${name}`, ext), "utf8");
    try {
      return {
        assets: read("assets.js"),
        background: read("background.js"),
        diff: read("diff-updater.js"),
        storage: read("storage.js"),
        start: read("start.js"),
        vapi: read("vapi-background.js"),
      };
    } finally {
      remove();
    }
  });
  try {
    return await built;
  } catch (error) {
    if (!(error instanceof OfflineError)) throw error;
    return t.skip(error.message);
  }
}

function block(source, inside) {
  const at = source.indexOf(inside);
  assert.notEqual(at, -1, `storage.js has ${inside.trim()}`);
  const end = source.indexOf("\n}\n", at) + 3;
  return source.slice(source.lastIndexOf("\n{\n", at) + 1, end);
}

function shippedFunction(source, from) {
  const at = source.indexOf(from);
  assert.notEqual(at, -1, `uBlock Origin has ${from.trim()}`);
  return source.slice(at, source.indexOf("\n};\n", at) + 4);
}

function shippedIntFromVersion(source) {
  const found = /^    intFromVersion: function\(s\) \{\n[\s\S]*?^    \},\n/m.exec(source)?.[0];
  assert.ok(found, "vapi-background.js compares versions");
  return vm.runInNewContext(`({${found}})`).intFromVersion;
}

function clock() {
  let now = 0;
  let next = 1;
  const timers = new Map();
  const settle = () => new Promise((done) => setImmediate(done));
  return {
    now: () => now,
    set(run, ms) {
      const id = next++;
      timers.set(id, { at: now + ms, id, run });
      return id;
    },
    clear: (id) => timers.delete(id),
    async runTo(end) {
      for (;;) {
        await settle();
        const due = [...timers.values()].filter((timer) => timer.at <= end).sort((a, b) => a.at - b.at || a.id - b.id)[0];
        if (!due) break;
        timers.delete(due.id);
        now = due.at;
        due.run();
      }
      now = end;
    },
  };
}

function start(source, { disk = {}, chosen = CHOSEN, arrives = {}, catalogueMs = 0, version = "1.77.4b53", lastVersion = version, texts, savedMagic = 1 } = {}) {
  const time = clock();
  const later = (ms, value) => new Promise((done) => time.set(() => done(value), ms));
  const engine = () => ({
    acceptedCount: 0,
    discardedCount: 0,
    collected: [],
    active: [],
    reset() {
      this.collected = [];
      this.active = [];
    },
    fromCompiled(list) {
      this.collected.push(list);
    },
    freeze() {
      this.active = this.collected.slice();
    },
    toSelfie() {
      return { active: this.active.slice() };
    },
    fromSelfie(saved) {
      if (saved.damaged) throw new TypeError("Bad selfie");
      this.active = saved.active.slice();
      return true;
    },
  });
  const network = engine();
  const extended = engine();
  const recompiled = [];
  const µb = {
    hiddenSettings: { selfieDelayInSeconds: 3 },
    systemSettings: { compiledMagic: 1, selfieMagic: 1 },
    userFiltersPath: "user-filters",
    compiledFormatChanged: false,
    badLists: new Map(),
    isTrustedList: () => false,
    extractFilterListMetadata() {},
    compileFilters(text, { assetKey }) {
      recompiled.push(assetKey);
      return `${µb.systemSettings.compiledMagic}\n${text}`;
    },
    userSettings: {},
    inMemoryFilters: [],
    availableFilterLists: {},
    selectedFilterLists: chosen.slice(),
    selfieIsInvalid: false,
    readyToFilter: false,
    loadRedirectResources: async () => true,
    getAvailableLists: () => later(catalogueMs, Object.fromEntries(µb.selectedFilterLists.map((key) => [key, { off: false }]))),
    getCompiledFilterList(assetKey) {
      const { ms = 0, error, fails } = arrives[assetKey] ?? {};
      return later(ms).then(() => {
        if (fails) throw new Error("can't be compiled");
        return error ? { assetKey, content: "", error } : { assetKey, content: assetKey === "user-filters" ? "" : assetKey };
      });
    },
    applyCompiledFilters(content) {
      if (content === "") return;
      network.fromCompiled(content);
      extended.fromCompiled(content);
    },
  };
  const defer = {
    create: (run) => {
      let id;
      return {
        off: () => time.clear(id),
        on(ms, ...args) {
          id = time.set(() => run(...args), ms);
        },
        offon({ sec }) {
          time.clear(id);
          id = time.set(run, sec * 1000);
        },
      };
    },
  };
  const context = vm.createContext({
    µb,
    vAPI: {
      alarms: { clear() {}, create() {} },
      app: { version, intFromVersion: shippedIntFromVersion(source.vapi) },
      defer,
      Net: { canSuspend: () => false },
      net: { unsuspend() {} },
      storage: { set() {} },
    },
    io: {
      hasPendingUpdates: () => false,
      get: async (assetKey) => ({ assetKey, content: texts[assetKey] }),
      toCache: async (key, value) => {
        disk[key] = plain(value);
      },
      fromCache: async (key) => (disk[key] === undefined ? "" : vm.runInContext(`(${JSON.stringify(disk[key])})`, context)),
      remove: (pattern) => {
        for (const key of Object.keys(disk)) if (pattern.test(key)) delete disk[key];
      },
    },
    staticNetFilteringEngine: network,
    staticExtFilteringEngine: extended,
    redirectEngine: { freeze() {}, invalidateResourcesSelfie() {} },
    staticFilteringReverseLookup: { resetLists() {} },
    cacheStorage: { set() {} },
    logger: { writeOne() {} },
    ubolog() {},
    broadcast() {},
    filteringBehaviorChanged() {},
  });
  const functions = `let lastVersionInt = 0, thisVersionInt = 0;
  ${shippedFunction(source.start, "const onVersionReady = async lastVersion => {\n")}
  ${shippedFunction(source.start, "const onCacheSettingsReady = async (fetched = {}) => {\n")}
  ${texts ? shippedFunction(source.storage, "µb.getCompiledFilterList = async function(assetKey) {\n") : ""}
  µb.start = async () => {
    await onVersionReady(${JSON.stringify(lastVersion)});
    await onCacheSettingsReady({ compiledMagic: ${savedMagic}, selfieMagic: 1 });
    if (await µb.selfieManager.load() !== true) await µb.loadFilterLists();
    else µb.usedSaved = true;
    µb.readyToFilter = true;
  };`;
  vm.runInContext(`${block(source.storage, "const loadedListKeys = [];")}\n${block(source.storage, "µb.selfieManager = { load, create, destroy };")}\n${functions}`, context);
  return { µb, disk, network, extended, time, recompiled, context };
}

async function nextStart(source, disk, options = {}) {
  const next = start(source, { disk: structuredClone(disk), ...options });
  void next.µb.start();
  await next.time.runTo(60_000);
  return next;
}

const lists = CHOSEN.filter((key) => key !== "user-filters");

test("uBlock Origin that ends before a list arrives has every list at its next start", async (t) => {
  const source = await sources(t);
  if (!source) return;
  const first = start(source, { arrives: { easylist: { ms: 20_000 } } });
  void first.µb.start();
  await first.time.runTo(10_000);
  assert.equal(first.µb.readyToFilter, false);
  assert.deepEqual(Object.keys(first.disk), [], "nothing is saved while a list is loading");
  const next = await nextStart(source, first.disk);
  assert.deepEqual(next.network.active.toSorted(), lists.toSorted());
  assert.deepEqual(next.extended.active.toSorted(), lists.toSorted());
});

test("uBlock Origin that ends while it loads its lists again has every list at its next start", async (t) => {
  const source = await sources(t);
  if (!source) return;
  const arrives = {};
  const first = start(source, { arrives });
  void first.µb.start();
  await first.time.runTo(10_000);
  assert.deepEqual(Object.keys(first.disk).toSorted(), KEYS.toSorted(), "the complete engine is saved");
  arrives.easylist = { ms: 20_000 };
  void first.µb.loadFilterLists();
  await first.time.runTo(20_000);
  const next = await nextStart(source, first.disk);
  assert.deepEqual(next.network.active.toSorted(), lists.toSorted());
});

test("a list that can't be loaded is noted, and later starts still use the saved engine", async (t) => {
  const source = await sources(t);
  if (!source) return;
  for (const problem of [{ ms: 30_000, error: "timed out" }, { fails: true }]) {
    const first = start(source, { arrives: { [CHOSEN[2]]: problem } });
    void first.µb.start();
    await first.time.runTo(29_000);
    if (problem.ms) assert.deepEqual(Object.keys(first.disk), [], "nothing is saved while uBlock Origin waits for the list");
    await first.time.runTo(60_000);
    assert.deepEqual(first.disk[KEYS[0]].builtFrom, { chosen: CHOSEN, missing: [CHOSEN[2]] });
    const next = await nextStart(source, first.disk);
    assert.equal(next.µb.usedSaved, true);
    assert.deepEqual(plain(next.network.active), ["easylist"]);
  }
});

test("one profile's unfinished start leaves the other profile's saved engine alone", async (t) => {
  const source = await sources(t);
  if (!source) return;
  const cut = start(source, { arrives: { easylist: { ms: 20_000 } } });
  const whole = start(source);
  void cut.µb.start();
  void whole.µb.start();
  await Promise.all([cut.time.runTo(10_000), whole.time.runTo(10_000)]);
  assert.equal((await nextStart(source, whole.disk)).µb.usedSaved, true);
  assert.deepEqual((await nextStart(source, cut.disk)).network.active.toSorted(), lists.toSorted());
});

test("a saved engine without a note of its lists is built again, and only once", async (t) => {
  const source = await sources(t);
  if (!source) return;
  const earlier = {
    [KEYS[0]]: { magic: 1, availableFilterLists: { easylist: { off: false } } },
    [KEYS[1]]: { active: ["easylist"] },
    [KEYS[2]]: { active: [] },
  };
  const next = await nextStart(source, earlier);
  assert.equal(next.µb.usedSaved, undefined);
  assert.deepEqual(next.network.active.toSorted(), lists.toSorted());
  assert.equal((await nextStart(source, next.disk)).µb.usedSaved, true);
});

test("an incomplete engine saved by an earlier version is replaced by a complete one at the first start after the update", async (t) => {
  const source = await sources(t);
  if (!source) return;
  const earlier = {
    [KEYS[0]]: { magic: 1, availableFilterLists: { easylist: { off: false } } },
    [KEYS[1]]: { active: ["easylist"] },
    [KEYS[2]]: { active: [] },
  };
  const next = await nextStart(source, earlier, { lastVersion: "1.77.4b45" });
  assert.equal(next.µb.usedSaved, undefined);
  assert.deepEqual(next.network.active.toSorted(), lists.toSorted());
  assert.deepEqual(next.disk[KEYS[0]].builtFrom, { chosen: CHOSEN, missing: [] });
  assert.deepEqual(next.disk[KEYS[2]].active.toSorted(), lists.toSorted());
  const later = await nextStart(source, next.disk);
  assert.equal(later.µb.usedSaved, true);
  assert.deepEqual(plain(later.network.active).toSorted(), lists.toSorted());
});

test("a saved engine is built again when other lists are chosen", async (t) => {
  const source = await sources(t);
  if (!source) return;
  const { disk } = await nextStart(source, {});
  assert.equal((await nextStart(source, disk, { chosen: CHOSEN.toReversed() })).µb.usedSaved, true);
  const next = await nextStart(source, disk, { chosen: ["easylist"] });
  assert.equal(next.µb.usedSaved, undefined);
  assert.deepEqual(plain(next.network.active), ["easylist"]);
});

test("a saved part that can't be read never becomes part of a new saved engine", async (t) => {
  const source = await sources(t);
  if (!source) return;
  const { disk } = await nextStart(source, {});
  disk[KEYS[1]] = { damaged: true };
  const first = start(source, { disk, catalogueMs: 20_000 });
  void first.µb.start();
  await first.time.runTo(10_000);
  assert.deepEqual(Object.keys(first.disk), [], "nothing is saved before the lists are loaded again");
  const next = await nextStart(source, first.disk);
  assert.deepEqual(next.extended.active.toSorted(), lists.toSorted());
});

const texts = Object.fromEntries(CHOSEN.map((key) => [key, `${key} saved text`]));
const compiledBefore = (magic) => Object.fromEntries(CHOSEN.map((key) => [`compiled/${key}`, `${magic}\n${key} compiled before`]));

test("an update keeps the compiled lists and compiles only My filters again, once", async (t) => {
  const source = await sources(t);
  if (!source) return;
  const { disk } = await nextStart(source, compiledBefore(1), { texts });
  const expected = ["1\nuser-filters saved text", ...lists.map((key) => `1\n${key} compiled before`)];
  const next = await nextStart(source, disk, { texts, lastVersion: "1.77.4b52" });
  assert.equal(next.µb.usedSaved, undefined, "the saved engine is built again");
  assert.deepEqual(next.recompiled, ["user-filters"]);
  assert.deepEqual(next.network.active.toSorted(), expected.toSorted());
  assert.equal(next.disk["compiled/user-filters"], expected[0]);
  void next.µb.loadFilterLists();
  await next.time.runTo(120_000);
  assert.deepEqual(next.recompiled, ["user-filters"], "later loads use the compiled copy of My filters");
  const later = await nextStart(source, next.disk, { texts });
  assert.equal(later.µb.usedSaved, true);
  assert.deepEqual(later.recompiled, []);
});

test("an update from before 1.77.4b45, whose packaged lists were older, compiles every list again", async (t) => {
  const source = await sources(t);
  if (!source) return;
  for (const [lastVersion, expected] of [["1.77.2b40", CHOSEN], ["1.77.4b43", CHOSEN], ["1.77.4b45", ["user-filters"]]]) {
    const next = await nextStart(source, compiledBefore(1), { texts, lastVersion });
    assert.deepEqual(next.recompiled.toSorted(), expected.toSorted(), lastVersion);
  }
});

test("a changed compiledMagic compiles every list again, with or without an update", async (t) => {
  const source = await sources(t);
  if (!source) return;
  for (const lastVersion of ["1.77.4b52", undefined]) {
    const { disk } = await nextStart(source, compiledBefore(1), { texts });
    const next = await nextStart(source, { ...disk, ...compiledBefore(0) }, { texts, savedMagic: 0, lastVersion });
    assert.equal(next.µb.usedSaved, undefined);
    assert.deepEqual(next.recompiled.toSorted(), CHOSEN.toSorted());
    assert.deepEqual(next.network.active.toSorted(), CHOSEN.map((key) => `1\n${key} saved text`).toSorted());
  }
});

async function updatingProfile(source, disk, replies) {
  const { context, µb, time, network } = await nextStart(source, disk);
  assert.equal(µb.usedSaved, true);
  const settings = ["autoUpdateDelayAfterLaunch", "autoUpdateAssetFetchPeriod", "autoUpdatePeriod", "selfieDelayInSeconds"];
  for (const key of settings) µb.hiddenSettings[key] = Number(new RegExp(`${key}: (\\d+),`).exec(source.background)[1]);
  µb.hiddenSettings.userResourcesLocation = "unset";
  µb.assetsJsonPath = "assets.json";
  const snapshot = network.toSelfie.bind(network);
  network.toSelfie = () => ({ ...snapshot(), data: new Uint8Array(12_900_000) });
  const writes = [];
  const requests = [];
  const cache = {
    "assetSourceRegistry:assets.json": {},
    assetCacheRegistry: {},
  };
  for (const key of Object.keys(disk)) {
    cache.assetCacheRegistry[key] = { writeTime: 1 };
    cache[`cache/${key}`] = disk[key];
  }
  for (const key of lists) {
    cache["assetSourceRegistry:assets.json"][key] = { content: "filters", contentURL: [`https://example.org/${key}`], hasRemoteURL: true, updateAfter: 0 };
    cache.assetCacheRegistry[key] = { writeTime: 1, resourceTime: 10 };
    cache[`cache/${key}`] = texts[key];
    cache[`cache/compiled/${key}`] = `1\n${texts[key]}`;
    cache.assetCacheRegistry[`compiled/${key}`] = { writeTime: 1 };
  }
  Object.assign(context, {
    i18n$: String,
    orphanizeString: String,
    Blob,
    Date: class extends Date {
      static now = time.now;
    },
    cacheStorage: {
      get: async (key) => vm.runInContext(`(${JSON.stringify({ [key]: cache[key] })})`, context),
      set: async (bin) => {
        Object.assign(cache, bin);
        writes.push(...Object.keys(bin).filter((key) => key.startsWith("cache/")));
      },
      remove: async (keys) => keys.forEach((key) => delete cache[key]),
    },
    fetchList: async (url) => {
      requests.push(time.now());
      return replies[url.slice("https://example.org/".length)];
    },
  });
  context.vAPI.storage.get = async () => ({ "user-filters": "" });
  context.vAPI.webextFlavor = { soup: new Set() };
  vm.runInContext(`
    ${source.assets.replace(/^import .*$/gm, "").replace("export default assets;", "io = assets;")}
    ${shippedFunction(source.storage, "µb.getCompiledFilterList = async function(assetKey) {")}
    ${block(source.storage, "const launchTimer = vAPI.defer.create(")}
    ${shippedFunction(source.storage, "µb.assetObserver = function(")}
    io.fetchFilterList = fetchList;
    io.addObserver(µb.assetObserver.bind(µb));
    µb.scheduleAssetUpdater({ auto: true, updateDelay: µb.hiddenSettings.autoUpdateDelayAfterLaunch * 1000 });
  `, context);
  return { time, writes, requests, cache, µb, context, network };
}

test("three warm profiles check unchanged lists at launch and an hour later without rewriting cached lists or engines", async (t) => {
  const source = await sources(t);
  if (!source) return;
  const { disk } = await nextStart(source, {});
  const replies = Object.fromEntries(lists.map((key) => [key, { content: texts[key], resourceTime: 10 }]));
  const profiles = await Promise.all([1, 2, 3].map(() => updatingProfile(source, disk, replies)));
  await Promise.all(profiles.map(({ time }) => time.runTo(4_300_000)));
  for (const { requests, writes, cache } of profiles) {
    assert.deepEqual(requests, [660000, 665000, 4270000, 4275000]);
    assert.deepEqual(writes, []);
    for (const key of lists) assert.ok(cache.assetCacheRegistry[key].writeTime >= 4_270_000);
  }
});

test("only the final engine is saved across all pairs of changed, identical, stale and failed downloads", async (t) => {
  const source = await sources(t);
  if (!source) return;
  const { disk } = await nextStart(source, {});
  const outcomes = {
    changed: (key) => ({ content: texts[key] + " new", resourceTime: 10 }),
    identical: (key) => ({ content: texts[key], resourceTime: 10 }),
    stale: (key) => ({ content: texts[key] + " old", resourceTime: 9 }),
    failed: () => ({ content: "", statusCode: 0 }),
  };
  for (const first of Object.keys(outcomes)) {
    for (const second of Object.keys(outcomes)) {
      const pair = [first, second];
      const replies = Object.fromEntries(lists.map((key, i) => [key, outcomes[pair[i]](key)]));
      const { time, writes, cache } = await updatingProfile(source, disk, replies);
      const changed = lists.filter((_, i) => pair[i] === "changed");
      await time.runTo(669_999);
      assert.deepEqual(writes.filter((key) => key.startsWith("cache/selfie/")), [], pair.join());
      if (changed.length) assert.equal(cache[`cache/${KEYS[0]}`], undefined, "a restart must not trust the old engine");
      await time.runTo(680_000);
      const expected = changed.flatMap((key) => [key, `compiled/${key}`]);
      if (changed.length) {
        expected.push(...KEYS);
        const saved = cache[`cache/${KEYS[2]}`];
        assert.equal(saved.data.byteLength, 12_900_000);
        assert.deepEqual(plain(saved.active).sort(), lists.map((key) => `1\n${changed.includes(key) ? replies[key].content : texts[key]}`).sort());
      }
      assert.deepEqual(writes.toSorted(), expected.map((key) => `cache/${key}`).sort(), pair.join());
    }
  }
});

test("identical bytes still repair missing lists and missing cached content", async (t) => {
  const source = await sources(t);
  if (!source) return;
  const { disk } = await nextStart(source, {});
  const replies = Object.fromEntries(lists.map((key) => [key, { content: texts[key], resourceTime: 10 }]));
  const { cache, µb, time, writes } = await updatingProfile(source, disk, replies);
  µb.ardiaBuiltFrom.missing.push(lists[0]);
  delete cache[`cache/${lists[1]}`];
  await time.runTo(680_000);
  for (const key of lists) assert.ok(writes.includes(`cache/${key}`));
  assert.deepEqual(plain(cache[`cache/${KEYS[0]}`].builtFrom.missing), []);
});

test("an unchanged validated diff repairs only a selected list missing from the saved engine", async (t) => {
  const source = await sources(t);
  if (!source) return;
  const key = lists[0];
  const checksum = Buffer.from(await crypto.subtle.digest("SHA-1", new TextEncoder().encode(texts[key]))).toString("hex");
  const patch = `diff name:${key} checksum:${checksum} lines:3\nd1 1\na1 1\n${texts[key]}`;
  for (const missing of [false, true]) {
    const { disk } = await nextStart(source, {}, { arrives: missing ? { [key]: { fails: true } } : {} });
    const { cache, context, time, network, writes, requests } = await updatingProfile(source, disk, {});
    assert.equal(network.active.includes(key), !missing);
    for (const list of lists) cache["assetSourceRegistry:assets.json"][list].updateAfter = 7;
    Object.assign(cache.assetCacheRegistry[key], { diffPath: "1970.1.1.1.diff", diffExpires: 0, diffName: key });
    if (missing) delete cache[`cache/compiled/${key}`];
    const done = Promise.withResolvers();
    context.Worker = class {
      postMessage = vm.runInNewContext(`${source.diff}\ndata => onmessage({ data })`, {
        AbortController,
        TextEncoder,
        URL,
        crypto,
        Date: context.Date,
        clearTimeout: time.clear,
        setTimeout: time.set,
        fetch: async (url) => ({ ok: true, url: url.href, text: async () => patch }),
        postMessage: (data) => queueMicrotask(() => this.onmessage({ data })),
      });
      terminate = done.resolve;
    };
    await time.runTo(660_000);
    await done.promise;
    await time.runTo(680_000);
    assert.deepEqual(requests, []);
    assert.deepEqual(plain(cache[`cache/${KEYS[0]}`].builtFrom.missing), []);
    if (missing) {
      assert.ok(network.active.includes(`1\n${texts[key]}`));
      assert.ok(cache[`cache/${KEYS[2]}`].active.includes(`1\n${texts[key]}`));
      assert.deepEqual(writes.toSorted(), [key, `compiled/${key}`, ...KEYS].map((name) => `cache/${name}`).sort());
    } else {
      assert.deepEqual(writes, []);
    }
  }
});

test("a queued save alarm at startup leaves a valid engine untouched", async (t) => {
  const source = await sources(t);
  if (!source) return;
  const { disk } = await nextStart(source, {});
  const { µb, context, time } = await nextStart(source, disk);
  assert.equal(µb.usedSaved, true);
  const writes = [];
  context.io.toCache = async (key) => writes.push(key);
  µb.alarmQueue = ["createSelfie"];
  const queue = source.start.match(/while \( µb\.alarmQueue\.length !== 0 \) \{[\s\S]*?^    \}/m);
  assert.ok(queue);
  vm.runInContext(`const selfieIsValid = true;\n${queue[0]}`, context);
  await time.runTo(120_000);
  assert.deepEqual(writes, []);
});
