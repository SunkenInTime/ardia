import { deepStrictEqual } from "node:assert";
import { resolve } from "node:path";
import { diff, type Row, type View } from "../src/browse/changes/report.ts";
import { diffAgainst, type ShownSnapshot } from "../src/browse/snapshot/since.ts";
import { MAX_FRAME_DEPTH, refsOf, stitchFrames } from "../src/browse/snapshot/collect.ts";
import { interactiveListed } from "../src/browse/snapshot/render.ts";
import { Node } from "../src/browse/snapshot/tree.ts";
import type { Refs } from "../src/browse/state/refs.ts";
import type { Page } from "../src/browse/state/page.ts";

const root = process.argv[2];
const candidate = { diff, diffAgainst, stitchFrames, refsOf, interactiveListed };
const control: typeof candidate | null = root ? {
  diff: (await import(resolve(root, "src/browse/changes/report.ts"))).diff,
  diffAgainst: (await import(resolve(root, "src/browse/snapshot/since.ts"))).diffAgainst,
  interactiveListed: (await import(resolve(root, "src/browse/snapshot/render.ts"))).interactiveListed,
  refsOf: (await import(resolve(root, "src/browse/snapshot/collect.ts"))).refsOf,
  stitchFrames: (await import(resolve(root, "src/browse/snapshot/collect.ts"))).stitchFrames,
} : null;

async function measure(name: string, run: (api: typeof candidate) => unknown, iterations = 10) {
  if (control) deepStrictEqual(await run(candidate), await run(control));
  const samples = new Map([[candidate, [] as number[]]]);
  if (control) samples.set(control, []);
  for (let round = 0; round < 40; round++) {
    const order = [...samples.keys()];
    if (round % 2) order.reverse();
    for (const api of order) {
      const start = performance.now();
      for (let i = 0; i < iterations; i++) await run(api);
      if (round >= 9) samples.get(api)!.push((performance.now() - start) / iterations);
    }
  }
  const median = (api: typeof candidate) => samples.get(api)!.sort((a, b) => a - b)[15]!.toFixed(4);
  console.log(name, control ? median(control) + " →" : "", median(candidate), "ms");
}

const rows = Array.from({ length: 2000 }, (_, i): Row => ({
  ref: "e" + i, level: 1, role: "textbox", name: "Field " + i, value: "", attrs: [], line: "",
}));
const view = (entries: Row[]): View => ({ target: "T", title: "Form", url: "https://example.org", loader: "L", entries, containers: new Set() });
const list = (entries: Row[]) => entries.map(({ ref, name, value }) => {
  const key = 'textbox "' + name + '" ' + value;
  return { ref, key, text: "- " + key + " [ref=" + ref + "]" };
});
const before = view(rows);
const shown: ShownSnapshot = { ...before, instance: null, mainLoader: "L", frame: "F", navigations: 0, command: 1, scope: "interactive", listed: list(rows) };
for (const name of ["unchanged", "dynamic form", "virtual window", "stale refs"]) {
  const next = rows.map((row, i) => {
    if (name === "dynamic form" && i % 100 === 0) return { ...row, value: "updated", attrs: ["required"] };
    if (name === "stale refs" && i % 10 === 0) return { ...row, ref: "e" + (2000 + i) };
    if (name === "virtual window" && i < 100) return { ...row, ref: "e" + (2000 + i), name: "New " + i };
    return { ...row, attrs: [] };
  });
  if (name === "virtual window") next.push(...next.splice(0, 100));
  const after = view(next);
  const listed = list(next);
  const full = listed.map((entry) => entry.text).join("\n");
  await measure(name + " snapshot", (api) => api.diffAgainst(shown, listed, full, 2, shown.url));
  await measure(name + " action", (api) => api.diff(before, after));
}

const page = {
  frames: new Set(Array.from({ length: MAX_FRAME_DEPTH + 1 }, (_, i) => String(i))),
  frameSessions: new Map(), sessionFor: () => null, loader: () => "L",
  async send(method: string, params: Record<string, unknown>) {
    if (method === "DOM.describeNode") return { node: { frameId: String(params["backendNodeId"]) } };
    return { nodes: [{ nodeId: "n", role: { value: "Iframe" }, backendDOMNodeId: Number(params["frameId"]) + 1, childIds: [] }] };
  },
} as unknown as Page;
await measure("nested frames (mock transport)", async (api) => {
  const result = await api.stitchFrames(page, [new Node("Iframe", "", "", new Map(), 1)], "0");
  deepStrictEqual(result.frames, MAX_FRAME_DEPTH);
  return result;
});

const state = { instance: null, noteSeen() {} } as unknown as Refs;
const controls = rows.map((row, i) => new Node(row.role, row.name, "", new Map(), i + 1, [], row.ref, null, null, "0"));
await measure("reference indexing", (api) => api.refsOf(state, page, controls));

const options = rows.slice(0, 500).map((row) => [0, new Node("option", row.name)] as const);
await measure("500 enabled options", (api) => api.interactiveListed(options, false).map((line) => line.text), 1);
