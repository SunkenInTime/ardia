import { afterEach, expect, test } from "bun:test";
import fs from "node:fs";
import path from "node:path";
import "./libc-loaded.ts";
import { cloneRefusal } from "../src/browse/commands/tabs.ts";
import { announcePath } from "../src/browse/daemon/announce.ts";
import { controlFilePath, type Endpoint, fromControl } from "../src/browse/endpoint.ts";
import { appCall, appTabMap, openProfileTab, OtherInstance, resetControlPool, SocketFull } from "../src/browse/state/apptabs.ts";
import { openLink } from "../src/browse/state/controllink.ts";
import { State } from "../src/browse/state/state.ts";
import { tabCapabilities } from "../src/browse/state/tabtools.ts";
import { announceCaller as announceTester } from "../src/scripts/test-run.ts";
import { FakeArdia } from "./fake-ardia.ts";
import { scratch } from "./m3/daemon-helpers.ts";

const cleanups: (() => unknown)[] = [];
const SRC = path.resolve(import.meta.dir, "..", "src");

afterEach(async () => {
  resetControlPool();
  for (const clean of cleanups.splice(0).reverse()) await clean();
});

async function sessionOf(pid: number): Promise<{ state: State; endpoint: Endpoint; ardia: FakeArdia }> {
  const found = scratch();
  cleanups.push(() => found.done());
  const file = controlFilePath(found.data);
  fs.mkdirSync(path.dirname(file), { recursive: true, mode: 0o700 });
  fs.writeFileSync(file, JSON.stringify({ port: 9222, browser: "/devtools/browser/abc-123", token: "t".repeat(43), pid, generation: 1 }), { mode: 0o600 });
  const ardia = await new FakeArdia(announcePath(file)).start();
  cleanups.push(() => ardia.stop());
  ardia.replies.set("windows", () => []);
  ardia.replies.set("methods", () => [{ name: "tabs.act" }]);
  ardia.replies.set("profiles.list", () => [{ id: "p-work", name: "Work" }]);
  ardia.replies.set("apply", () => ({ ok: true, results: [{ op: "open", tabs: ["tab-1"] }] }));
  const endpoint = await fromControl(file, null, () => Promise.reject(new SocketFull()));
  const state = new State({ session: "s1", key: "k1", owner: "k1", browseFd: null, dataDir: found.data, dataRoot: null, noAutoDialog: false, pinTab: false }, async () => endpoint);
  state.endpoint = endpoint;
  state.caller = { name: "test", app: null };
  return { state, endpoint, ardia };
}

const PATHS: Record<string, { run: (state: State) => Promise<unknown>; asks: string }> = {
  "a control call": { run: (state) => appCall(state, "tabs.clone", { tab: "tab-1" }), asks: "tabs.clone" },
  "a pooled read": { run: (state) => appCall(state, "windows", null), asks: "windows" },
  "opening a tab in a profile": { run: (state) => openProfileTab(state, "Work"), asks: "apply" },
  "the tab list": { run: (state) => appTabMap(state), asks: "windows" },
  "the list of methods": { run: (state) => tabCapabilities(state), asks: "methods" },
  "a kept link": { run: async (state) => (await openLink(state))?.close(), asks: "hello" },
  "naming the caller of a userscript test": { run: (state) => announceTester(state.endpoint as Endpoint, new AbortController().signal), asks: "hello" },
  "naming the caller": { run: (state) => state.announceCaller(state.endpoint), asks: "hello" },
};

for (const [name, { run, asks }] of Object.entries(PATHS)) {
  test(`after a full socket, ${name} says nothing to another Ardia and still reaches its own`, async () => {
    const other = await sessionOf(process.ppid);
    expect([other.endpoint.ws.endsWith("t".repeat(43)), other.endpoint.control]).toEqual([true, other.ardia.path]);
    await run(other.state).catch(() => {});
    expect(other.ardia.connections).toBeGreaterThan(0);
    expect(other.ardia.requests).toEqual([]);
    const own = await sessionOf(process.pid);
    await run(own.state);
    expect(own.ardia.of(asks).length).toBeGreaterThan(0);
  });
}

test("a session that reaches another Ardia says so", async () => {
  const { state } = await sessionOf(process.ppid);
  const why = { text: expect.stringContaining("Another Ardia answers"), code: "unreachable" };
  expect(await openProfileTab(state, "Work").catch((error: unknown) => error)).toMatchObject(why);
  expect(cloneRefusal(new OtherInstance())).toMatchObject(why);
});

test("connections of one Ardia are never lent to a session of another on the same path", async () => {
  const { state } = await sessionOf(process.pid);
  await appCall(state, "windows", null);
  state.endpoint = { ...(state.endpoint as Endpoint), servedBy: process.ppid };
  expect(await appCall(state, "windows", null).catch((error: unknown) => error)).toBeInstanceOf(OtherInstance);
});

test("every way to the control socket names the process it expects", () => {
  const sources = (fs.readdirSync(SRC, { recursive: true }) as string[]).filter((file) => file.endsWith(".ts")).map((file) => [file, fs.readFileSync(path.join(SRC, file), "utf8")] as const);
  const calls = (call: RegExp) => sources.flatMap(([file, text]) => [...text.matchAll(call)].map((found) => `${file}: ${found[0]}`)).sort();
  expect(calls(/(?<!function )\bcontrolCall\(.*/gu)).toEqual([expect.stringMatching(/^browse\/state\/apptabs\.ts: .*signal, state\.endpoint\?\.servedBy \?\? null\b/u)]);
  expect(calls(/(?<!function )\bcontrolGrant\(.*/gu)).toEqual([expect.stringMatching(/DEVTOOLS_ENDPOINT_TIMEOUT, signal, servedBy[,)]/u)]);
  const passing = [...calls(/(?<!function )\bannounce\(.*/gu), ...calls(/ControlLink\.open\(.*/gu)];
  expect(passing.map((call) => call.split(":")[0])).toEqual(["browse/state/state.ts", "scripts/test-run.ts", "browse/state/controllink.ts"]);
  for (const call of passing) expect(call).toContain("servedBy ?? null");
});
