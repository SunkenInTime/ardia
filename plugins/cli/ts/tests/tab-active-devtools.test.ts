import { describe, expect, test } from "bun:test";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import "./libc-loaded.ts";
import { SOCKET_FILE } from "../src/browse/daemon/announce.ts";
import { State } from "../src/browse/state/state.ts";

async function startWindowsSocket(windows: unknown[]): Promise<{ dir: string; calls: string[]; close: () => Promise<void> }> {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "ardia-213-"));
  const socketPath = path.join(dir, SOCKET_FILE);
  const calls: string[] = [];
  const sockets = new Set<net.Socket>();
  const server = net.createServer((conn) => {
    sockets.add(conn);
    conn.on("close", () => sockets.delete(conn));
    conn.on("error", () => {});
    let buf = "";
    conn.on("data", (chunk) => {
      buf += chunk.toString("utf8");
      for (let nl = buf.indexOf("\n"); nl >= 0; nl = buf.indexOf("\n")) {
        const line = buf.slice(0, nl);
        buf = buf.slice(nl + 1);
        const msg = JSON.parse(line) as { id: number; method: string };
        if (msg.method === "hello") {
          conn.write(`${JSON.stringify({ id: msg.id, result: { app: "Ardia", version: "0.2.51", protocol: 4, minClientProtocol: 4 } })}\n`);
          continue;
        }
        calls.push(msg.method);
        if (msg.method === "windows") conn.write(`${JSON.stringify({ id: msg.id, result: windows })}\n`);
        else conn.write(`${JSON.stringify({ id: msg.id, error: { code: "unknown_method", message: "unknown" } })}\n`);
      }
    });
  });
  await new Promise<void>((resolve) => server.listen(socketPath, resolve));
  return {
    dir,
    calls,
    close: async () => {
      for (const socket of sockets) socket.destroy();
      sockets.clear();
      await new Promise<void>((resolve) => server.close(() => resolve()));
      fs.rmSync(dir, { recursive: true, force: true });
    },
  };
}

describe("tab active on DevTools endpoints (#213)", () => {
  test("prefers focused window active tab via control socket without probing background or hung CDP tabs", async () => {
    const sock = await startWindowsSocket([
      { id: "win-bg", focused: false, tabs: [{ id: "tab-1", active: true, targetId: "T_BG" }] },
      {
        id: "win-fg",
        focused: true,
        tabs: [
          { id: "tab-2", active: false, targetId: "T_SESSION_BG" },
          { id: "tab-3", active: true, targetId: "T_REAL_ACTIVE" },
          { id: "tab-4", active: false, targetId: "T_HUNG" },
        ],
      },
    ]);
    try {
      const state = new State({ session: "c", key: "", browseFd: null, noAutoDialog: false, pinTab: false, dataDir: sock.dir }, () => Promise.reject(new Error("unused")));
      state.endpoint = { ws: "ws://127.0.0.1:9377/devtools/browser/1", source: "--port 9377", explicit: true, active: null, instance: "127.0.0.1:9377/devtools/browser/1" };
      state.targetInfos = new Map([
        ["T_SESSION_BG", { targetId: "T_SESSION_BG", type: "page", url: "https://example.test/bg" }],
        ["T_BG", { targetId: "T_BG", type: "page", url: "https://example.test/other-win" }],
        ["T_HUNG", { targetId: "T_HUNG", type: "page", url: "https://example.test/hung" }],
        ["T_REAL_ACTIVE", { targetId: "T_REAL_ACTIVE", type: "page", url: "https://example.test/active" }],
      ]);
      state.refreshTargets = async () => [...state.targetInfos.values()];
      let probeCalls = 0;
      state.probe = async () => {
        probeCalls += 1;
        return [true, true];
      };

      const target = await state.takeActive();
      expect(target).toBe("T_REAL_ACTIVE");
      expect(probeCalls).toBe(0);
      expect(sock.calls).toContain("windows");
    } finally {
      await sock.close();
    }
  });

  test("CDP fallback returns immediately when a non-session active tab answers without waiting on a hung tab", async () => {
    const state = new State({ session: "c", key: "", browseFd: null, noAutoDialog: false, pinTab: false, dataDir: null }, () => Promise.reject(new Error("unused")));
    state.endpoint = { ws: "ws://127.0.0.1:9377/devtools/browser/1", source: "--port 9377", explicit: true, active: null, instance: "127.0.0.1:9377/devtools/browser/1" };
    state.opened.add("T_OPENED_BG");
    state.targetInfos = new Map([
      ["T_OPENED_BG", { targetId: "T_OPENED_BG", type: "page", url: "https://example.test/opened" }],
      ["T_HUNG", { targetId: "T_HUNG", type: "page", url: "https://example.test/hung" }],
      ["T_ACTIVE", { targetId: "T_ACTIVE", type: "page", url: "https://example.test/active" }],
    ]);
    state.refreshTargets = async () => [...state.targetInfos.values()];
    let releaseHung: () => void = () => {};
    state.probe = async (targetId: string) => {
      if (targetId === "T_HUNG") {
        await new Promise<void>((resolve) => {
          releaseHung = resolve;
        });
        return [false, false];
      }
      if (targetId === "T_ACTIVE") return [true, true];
      return [true, true];
    };

    try {
      const target = await state.takeActive();
      expect(target).toBe("T_ACTIVE");
    } finally {
      releaseHung();
    }
  });
});
