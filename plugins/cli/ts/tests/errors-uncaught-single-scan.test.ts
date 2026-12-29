import { describe, expect, test } from "bun:test";
import { mkdtempSync, rmSync } from "node:fs";
import { createServer, type Socket } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import "./libc-loaded.ts";
import { cmdErrors } from "../src/browse/capture/console.ts";
import { Ctx } from "../src/browse/commands/ctx.ts";
import { SOCKET_FILE } from "../src/browse/daemon/announce.ts";
import { Page } from "../src/browse/state/page.ts";
import { ERROR_DETAIL } from "../src/browse/state/records.ts";
import { State } from "../src/browse/state/state.ts";
import { cleanup, rig } from "./m3/capture-helpers.ts";

function dataMap(sourceFile: string): string {
  const payload = JSON.stringify({
    version: 3,
    sources: [sourceFile],
    names: [],
    mappings: "AAAA",
  });
  return `data:application/json;base64,${Buffer.from(payload, "utf8").toString("base64")}`;
}

async function startControlSocket(onRequest: (method: string, params: Record<string, unknown>) => unknown): Promise<{ dir: string; close: () => Promise<void> }> {
  const dir = mkdtempSync(join(tmpdir(), "ardia-215-"));
  const socketPath = join(dir, SOCKET_FILE);
  const sockets = new Set<Socket>();
  const server = createServer((conn) => {
    sockets.add(conn);
    conn.on("close", () => sockets.delete(conn));
    conn.on("error", () => {});
    let buf = "";
    conn.on("data", (chunk) => {
      buf += chunk.toString("utf8");
      for (let nl = buf.indexOf("\n"); nl >= 0; nl = buf.indexOf("\n")) {
        const line = buf.slice(0, nl).trim();
        buf = buf.slice(nl + 1);
        if (!line) continue;
        const req = JSON.parse(line) as { id: number; method: string; params?: Record<string, unknown> };
        if (req.method === "hello") {
          conn.write(`${JSON.stringify({ id: req.id, result: { app: "Ardia", version: "0.2.50", protocol: 4, minClientProtocol: 4 } })}\n`);
          continue;
        }
        const result = onRequest(req.method, req.params ?? {});
        conn.write(`${JSON.stringify({ id: req.id, result })}\n`);
      }
    });
  });
  await new Promise<void>((resolve) => server.listen(socketPath, resolve));
  return {
    dir,
    close: async () => {
      for (const socket of sockets) socket.destroy();
      sockets.clear();
      await new Promise<void>((resolve) => server.close(() => resolve()));
      rmSync(dir, { recursive: true, force: true });
    },
  };
}

describe("errors --uncaught single script scan (#215)", () => {
  test("scans scripts once across 10 errors and maps fallback frames per error", async () => {
    let debuggerEnables = 0;
    let debuggerDisables = 0;
    let emitScripts: (() => void) | null = null;
    const built = rig((method) => {
      if (method === "Debugger.enable") {
        debuggerEnables += 1;
        emitScripts?.();
        return {};
      }
      if (method === "Debugger.disable") {
        debuggerDisables += 1;
        return {};
      }
      return {};
    });
    try {
      const page = await built.state.page();
      page.runtimeOn = true;
      built.state.created.add(page.targetId);
      emitScripts = () => {
        for (const listener of [...built.state.listeners]) {
          listener(page, "Debugger.scriptParsed", { scriptId: "s0", url: "https://example.test/app-0.js", sourceMapURL: dataMap("src/zero.ts") });
          listener(page, "Debugger.scriptParsed", { scriptId: "s1", url: "https://example.test/app-1.js", sourceMapURL: dataMap("src/one.ts") });
          listener(page, "Debugger.scriptParsed", { scriptId: "s2", url: "https://example.test/unrelated.js", sourceMapURL: dataMap("src/unrelated.ts") });
        }
      };
      for (let i = 0; i < 10; i += 1) {
        const url = i % 2 === 0 ? "https://example.test/app-0.js" : "https://example.test/app-1.js";
        const entry: Record<string | symbol, unknown> = { text: `Error: boom ${i}` };
        entry[ERROR_DETAIL] = {
          details: { text: `Error: boom ${i}` },
          stack: [{ functionName: `fn${i}`, url, line: 0, column: 0 }],
        };
        page.errors.add(entry);
      }
      const res = await cmdErrors(built.ctx, ["--uncaught"]);
      expect(debuggerEnables).toBe(1);
      expect(debuggerDisables).toBe(1);
      const rows = (res.data as { errors: { stack: string[] }[] }).errors;
      expect(rows).toHaveLength(10);
      expect(rows[0]?.stack[0]).toContain("src/zero.ts:1:1");
      expect(rows[1]?.stack[0]).toContain("src/one.ts:1:1");
    } finally {
      cleanup();
    }
  });

  test("skips Debugger.enable when errors have no script URLs", async () => {
    let debuggerEnables = 0;
    const built = rig((method) => {
      if (method === "Debugger.enable") debuggerEnables += 1;
      return {};
    });
    try {
      const page = await built.state.page();
      page.runtimeOn = true;
      built.state.created.add(page.targetId);
      const e1: Record<string | symbol, unknown> = { text: "Error: bare" };
      e1[ERROR_DETAIL] = { details: { text: "Error: bare" }, stack: [] };
      page.errors.add(e1);
      const res = await cmdErrors(built.ctx, ["--uncaught"]);
      expect(debuggerEnables).toBe(0);
      expect((res.data as { errors: unknown[] }).errors).toHaveLength(1);
    } finally {
      cleanup();
    }
  });

  test("sends only each error's own sourceMaps to devtools.stackTrace while scanning once", async () => {
    let debuggerEnables = 0;
    let debuggerDisables = 0;
    const seenMapKeys: string[][] = [];
    const sock = await startControlSocket((method, params) => {
      if (method === "devtools.causeChainFunction") return {};
      if (method === "devtools.stackTrace") {
        const maps = (params["sourceMaps"] ?? {}) as Record<string, string>;
        seenMapKeys.push(Object.keys(maps).sort());
        return { chain: [{ name: "Error", message: "boom", frames: [] }], sourceMaps: Object.keys(maps) };
      }
      return {};
    });
    try {
      const state = new State({ session: "u215", key: "", browseFd: null, noAutoDialog: false, pinTab: false, dataDir: sock.dir }, () => Promise.reject(new Error("unused")));
      state.endpoint = { ws: "ws://127.0.0.1:9222/devtools/browser/1", source: "--port 9222", explicit: true, active: null, instance: "127.0.0.1:9222/devtools/browser/1" };
      state.targetInfos.set("T1", { targetId: "T1", type: "page", url: "https://example.test/", title: "Example" });
      state.current = "T1";
      state.created.add("T1");
      const page = new Page(state, "T1");
      page.runtimeOn = true;
      page.url = "https://example.test/";
      page.send = async (method: string) => {
        if (method === "Debugger.enable") {
          debuggerEnables += 1;
          for (const listener of [...state.listeners]) {
            listener(page, "Debugger.scriptParsed", { scriptId: "s0", url: "https://example.test/a.js", sourceMapURL: dataMap("src/a.ts") });
            listener(page, "Debugger.scriptParsed", { scriptId: "s1", url: "https://example.test/b.js", sourceMapURL: dataMap("src/b.ts") });
            listener(page, "Debugger.scriptParsed", { scriptId: "s2", url: "https://example.test/c.js", sourceMapURL: dataMap("src/c.ts") });
          }
          return {};
        }
        if (method === "Debugger.disable") {
          debuggerDisables += 1;
          return {};
        }
        return {};
      };
      state.pages.set("T1", page);
      state.page = async () => page;
      const ctx = new Ctx(state, {}, "", {}, null, "errors");
      const e1: Record<string | symbol, unknown> = { text: "Error: one" };
      e1[ERROR_DETAIL] = { details: { text: "Error: one" }, stack: [{ functionName: "a", url: "https://example.test/a.js", line: 0, column: 0 }] };
      const e2: Record<string | symbol, unknown> = { text: "Error: two" };
      e2[ERROR_DETAIL] = { details: { text: "Error: two" }, stack: [{ functionName: "b", url: "https://example.test/b.js", line: 0, column: 0 }] };
      page.errors.add(e1);
      page.errors.add(e2);
      await cmdErrors(ctx, ["--uncaught"]);
      expect(debuggerEnables).toBe(1);
      expect(debuggerDisables).toBe(1);
      expect(seenMapKeys).toEqual([["https://example.test/a.js"], ["https://example.test/b.js"]]);
    } finally {
      await sock.close();
      cleanup();
    }
  });
});
