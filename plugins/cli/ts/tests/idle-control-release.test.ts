import { expect, test } from "bun:test";
import { mkdirSync, writeFileSync } from "node:fs";
import http from "node:http";
import net from "node:net";
import path from "node:path";
import { createInterface } from "node:readline";
import "./libc-loaded.ts";
import { Ctx } from "../src/browse/commands/ctx.ts";
import { recordInteractions } from "../src/browse/commands/record.ts";
import { announcePath } from "../src/browse/daemon/announce.ts";
import { parseConfig } from "../src/browse/daemon/config.ts";
import { Daemon } from "../src/browse/daemon/server.ts";
import { controlFilePath, DEVTOOLS_ENDPOINT_METHOD } from "../src/browse/endpoint.ts";
import { closeFd } from "../src/browse/paths.ts";
import { controlCall, releaseControlGrants, resetControlPool } from "../src/browse/state/apptabs.ts";
import type { State } from "../src/browse/state/state.ts";
import { SOCKET_FULL } from "../src/full-socket.ts";
import { dumps } from "../src/json.ts";
import { until } from "./fake-ardia.ts";
import { FakeBrowser } from "./m3/core-helpers.ts";
import { config, quietWatchdog, scratch } from "./m3/daemon-helpers.ts";

const SLOTS_IN_RELEASED_APPS = 8;

class OpeningBrowser extends FakeBrowser {
  async open(): Promise<void> {}
}

async function fakeApp(socketFile: string) {
  const open = new Set<net.Socket>();
  const tokens = new Map<net.Socket, string>();
  let granted = 0;
  const devtools = http.createServer((request, response) => {
    const token = new URL(request.url ?? "/", "http://127.0.0.1").searchParams.get("token");
    response.statusCode = [...tokens.values()].includes(token ?? "") ? 200 : 403;
    response.end(JSON.stringify({ targetId: "TARGET" }));
  });
  await new Promise<void>((resolve) => devtools.listen(0, "127.0.0.1", resolve));
  const port = (devtools.address() as net.AddressInfo).port;
  const control = net.createServer((socket) => {
    socket.on("error", () => {});
    if (open.size >= SLOTS_IN_RELEASED_APPS) {
      socket.resume();
      socket.end(`${JSON.stringify({ id: null, error: { code: "policy_refused", message: SOCKET_FULL } })}\n`);
      return;
    }
    open.add(socket);
    socket.on("close", () => {
      open.delete(socket);
      tokens.delete(socket);
    });
    createInterface({ input: socket }).on("line", (line) => {
      const { id, method } = JSON.parse(line) as { id: number; method: string };
      let result: unknown = { app: "Ardia", version: "9.9", protocol: 4 };
      if (method === DEVTOOLS_ENDPOINT_METHOD) {
        granted += 1;
        const token = String.fromCharCode(96 + granted).repeat(43);
        tokens.set(socket, token);
        result = { port, token, generation: 3 };
      }
      socket.write(`${JSON.stringify({ id, result })}\n`);
    });
  });
  await new Promise<void>((resolve) => control.listen(socketFile, resolve));
  return {
    port,
    open,
    granted: () => granted,
    holding: () => tokens.size,
    async stop() {
      for (const socket of open) socket.destroy();
      await new Promise((resolve) => control.close(resolve));
      await new Promise((resolve) => devtools.close(resolve));
    },
  };
}

async function connectedSession(run: (session: { daemon: Daemon; app: Awaited<ReturnType<typeof fakeApp>>; socketFile: string; idle(): Promise<void> }) => Promise<void>) {
  const found = scratch();
  const file = controlFilePath(found.data, undefined, true);
  mkdirSync(path.dirname(file), { recursive: true, mode: 0o700 });
  const socketFile = announcePath(file);
  const app = await fakeApp(socketFile);
  writeFileSync(file, JSON.stringify({ port: app.port, browser: "/devtools/browser/abc-123", pid: process.pid, generation: 3 }), { mode: 0o600 });
  const daemon = quietWatchdog(new Daemon(parseConfig(dumps(config(found.data, "idle", { port: null }), "spaced"))));
  daemon.state.makeBrowser = () => new OpeningBrowser() as unknown as ReturnType<State["makeBrowser"]>;
  try {
    await daemon.state.connect();
    const idle = async () => {
      daemon.last = 100;
      await daemon.idleTick(daemon.last + daemon.connectedIdle + 1);
      expect(daemon.state.browser).toBeNull();
    };
    await run({ daemon, app, socketFile, idle });
  } finally {
    releaseControlGrants();
    resetControlPool();
    await app.stop();
    closeFd(daemon.lockFd);
    closeFd(daemon.dirFd);
    found.done();
  }
}

test("an idle session leaves its control slot to the next command", async () => {
  await connectedSession(async ({ app, socketFile, idle }) => {
    const others = Array.from({ length: SLOTS_IN_RELEASED_APPS - 1 }, () => net.connect(socketFile));
    try {
      await until(() => app.open.size === SLOTS_IN_RELEASED_APPS);
      await idle();
      await controlCall(socketFile, null, "windows", null, 5);
    } finally {
      for (const other of others) other.destroy();
    }
  });
});

test("the next command after an idle disconnect reconnects with a fresh token", async () => {
  await connectedSession(async ({ daemon, app, idle }) => {
    await idle();
    await daemon.state.connect();
    expect(await daemon.state.takeActive()).toBe("TARGET");
    expect(app.granted()).toBe(2);
    expect(app.holding()).toBe(1);
  });
});

test("record after an idle disconnect reconnects before it looks for the page", async () => {
  await connectedSession(async ({ daemon, app, idle }) => {
    await idle();
    const record = recordInteractions(new Ctx(daemon.state, {}, process.cwd(), {}, null, "record"), ["--idle", "100ms", "--timeout", "300ms"]);
    expect(await record.catch((error: unknown) => error)).toMatchObject({ code: "nothing_recorded" });
    expect(app.granted()).toBe(2);
  });
});

test("a reconnect that fails keeps no control connection", async () => {
  await connectedSession(async ({ daemon, app, idle }) => {
    await idle();
    daemon.state.makeBrowser = () => {
      const browser = new OpeningBrowser();
      browser.open = () => Promise.reject(new Error("the DevTools socket didn't open"));
      return browser as unknown as ReturnType<State["makeBrowser"]>;
    };
    await expect(daemon.state.connect()).rejects.toThrow("the DevTools socket didn't open");
    await until(() => app.holding() === 0, 2);
  });
});
