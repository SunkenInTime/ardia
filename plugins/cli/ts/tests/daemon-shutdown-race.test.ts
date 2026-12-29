import { afterAll, afterEach, describe, expect, setDefaultTimeout, test } from "bun:test";
import fs from "node:fs";
import net from "node:net";
import path from "node:path";
import { parseConfig } from "../src/browse/daemon/config.ts";
import { Daemon, EXIT_GRACE } from "../src/browse/daemon/server.ts";
import { exchange, linkOnFd } from "../src/browse/exchange.ts";
import { closeFd } from "../src/browse/paths.ts";
import { dumps } from "../src/json.ts";
import { connectAt } from "../src/libc.ts";
import { config, quietWatchdog, type Scratch, scratch, socketFile, until } from "./m3/daemon-helpers.ts";

setDefaultTimeout(30_000);
const home = process.cwd();
const made: Scratch[] = [];
const cleanups: (() => void | Promise<void>)[] = [];

function fresh(): Scratch {
  const found = scratch();
  made.push(found);
  return found;
}

function inProcess(found: Scratch, session: string, port = 9): Daemon {
  return quietWatchdog(new Daemon(parseConfig(dumps(config(found.data, session, {}, port), "spaced"))));
}

afterEach(async () => {
  process.chdir(home);
  for (const cleanup of cleanups.splice(0).reverse()) await cleanup();
});

afterAll(() => {
  for (const found of made.splice(0)) found.done();
});

describe("daemon shutdown connection draining", () => {
  test("connections already in the kernel accept queue when stop begins get session_closing instead of dropped sockets", async () => {
    const found = fresh();
    const daemon = inProcess(found, "backlog");
    const running = daemon.run();
    const sockPath = socketFile(found.data, daemon.key);
    expect(await until(() => fs.existsSync(sockPath), 5_000)).toBe(true);
    const dirFd = fs.openSync(found.browse, fs.constants.O_RDONLY);
    cleanups.push(() => closeFd(dirFd));
    const sockName = `${daemon.key}.sock`;
    const fds = [
      connectAt(dirFd, sockName, 5_000),
      connectAt(dirFd, sockName, 5_000),
      connectAt(dirFd, sockName, 5_000),
    ];
    const preWrittenFd = connectAt(dirFd, sockName, 5_000);
    const preWrittenLine = Buffer.from(`${JSON.stringify({ argv: ["script", "-e", "const ="], options: { json: true }, cwd: found.root, env: {}, stdin: "const =" })}\n`, "utf8");
    expect(fs.writeSync(preWrittenFd, preWrittenLine)).toBe(preWrittenLine.length);
    daemon.beginStop();
    const requests: [string, string[]][] = [
      ["script", ["script", "-e", "const ="]],
      ["--bad-flag", ["--bad-flag"]],
      ["session", ["session"]],
    ];
    const preWrittenReply = (async () => {
      const link = await linkOnFd(preWrittenFd);
      const raw = await exchange(link, Buffer.alloc(0), "script", 5);
      return JSON.parse(raw.toString("utf8")) as Record<string, unknown>;
    })();
    const replies = await Promise.all([
      preWrittenReply,
      ...fds.map(async (fd, index) => {
        const [command, argv] = requests[index]!;
        const link = await linkOnFd(fd);
        const line = Buffer.from(`${JSON.stringify({ argv, options: { json: true }, cwd: found.root, env: {}, stdin: null })}\n`, "utf8");
        const raw = await exchange(link, line, command, 5);
        return JSON.parse(raw.toString("utf8")) as Record<string, unknown>;
      }),
    ]);
    for (const reply of replies) {
      expect(reply["code"]).toBe("session_closing");
      expect(reply["exit"]).toBe(1);
    }
    expect(await running).toBe(0);
    expect(fs.existsSync(sockPath)).toBe(false);
  });

  test("an accepted connection still sending its request line settles cleanly on stop, while a silent peer aborts at settleTimeout", async () => {
    const found = fresh();
    const daemon = inProcess(found, "inread");
    daemon.settleTimeout = 0.4;
    const running = daemon.run();
    const sockPath = socketFile(found.data, daemon.key);
    expect(await until(() => fs.existsSync(sockPath), 5_000)).toBe(true);
    const socket = net.connect(sockPath);
    cleanups.push(() => {
      socket.destroy();
    });
    await new Promise<void>((resolve, reject) => {
      socket.once("connect", () => resolve());
      socket.once("error", reject);
    });
    expect(await until(() => daemon.pending === 1, 2_000)).toBe(true);
    let finished = false;
    void running.then(() => {
      finished = true;
    });
    daemon.beginStop();
    await Bun.sleep(40);
    expect(finished).toBe(false);
    const replyPromise = new Promise<string>((resolve, reject) => {
      const chunks: Buffer[] = [];
      socket.on("data", (chunk: Buffer) => chunks.push(chunk));
      socket.once("end", () => resolve(Buffer.concat(chunks).toString("utf8")));
      socket.once("close", () => resolve(Buffer.concat(chunks).toString("utf8")));
      socket.once("error", reject);
    });
    socket.write(`${JSON.stringify({ argv: ["--bad-flag"], options: { json: true }, cwd: found.root, env: {}, stdin: null })}\n`);
    const text = await replyPromise;
    expect(JSON.parse(text)).toMatchObject({ exit: 1, code: "session_closing" });
    expect(await running).toBe(0);

    const foundSilent = fresh();
    const silentDaemon = inProcess(foundSilent, "silent");
    silentDaemon.settleTimeout = 0.15;
    const silentRun = silentDaemon.run();
    const silentSock = socketFile(foundSilent.data, silentDaemon.key);
    expect(await until(() => fs.existsSync(silentSock), 5_000)).toBe(true);
    const silent = net.connect(silentSock);
    cleanups.push(() => {
      silent.destroy();
    });
    await new Promise<void>((resolve, reject) => {
      silent.once("connect", () => resolve());
      silent.once("error", reject);
    });
    expect(await until(() => silentDaemon.pending === 1, 2_000)).toBe(true);
    const started = performance.now();
    silentDaemon.beginStop();
    expect(await silentRun).toBe(0);
    expect(performance.now() - started).toBeLessThan(2_000);
  });

  test("a keep_alive connection queued when stop begins receives session_closing and finishes cleanly", async () => {
    const found = fresh();
    const daemon = inProcess(found, "persiststop");
    const running = daemon.run();
    const sockPath = socketFile(found.data, daemon.key);
    expect(await until(() => fs.existsSync(sockPath), 5_000)).toBe(true);
    const dirFd = fs.openSync(found.browse, fs.constants.O_RDONLY);
    cleanups.push(() => closeFd(dirFd));
    const fd = connectAt(dirFd, `${daemon.key}.sock`, 5_000);
    daemon.beginStop();
    const link = await linkOnFd(fd);
    const line = Buffer.from(`${JSON.stringify({ keep_alive: true, req_id: 7, argv: ["script", "-e", "const ="], options: {}, cwd: found.root, env: {}, stdin: null })}\n`, "utf8");
    const raw = await exchange(link, line, "script", 5);
    expect(JSON.parse(raw.toString("utf8"))).toMatchObject({ req_id: 7, exit: 1, code: "session_closing" });
    expect(await running).toBe(0);
  });

  test("unreachable before first connect exits only after idle grace and never kills a session that later connects", async () => {
    const found = fresh();
    const daemon = inProcess(found, "unreached");
    cleanups.push(() => {
      if (daemon.lockFd !== null) closeFd(daemon.lockFd);
      closeFd(daemon.dirFd);
    });
    const internals = daemon as unknown as { stopped: Promise<void> };
    let stopped = false;
    void internals.stopped.then(() => {
      stopped = true;
    });
    const [exitCode] = await daemon.execute({ argv: ["read"], options: { json: true }, cwd: found.root, env: {}, stdin: null });
    expect(exitCode).toBe(2);
    expect(daemon.state.restarted).toBe(false);

    await daemon.idleTick(daemon.last + 1.0);
    await Promise.resolve();
    expect(stopped).toBe(false);

    daemon.state.instance = "127.0.0.1:9222/devtools/browser/live";
    await daemon.idleTick(daemon.last + EXIT_GRACE + 1.0);
    await Promise.resolve();
    expect(stopped).toBe(false);

    daemon.state.instance = null;
    await daemon.idleTick(daemon.last + EXIT_GRACE + 1.0);
    expect(await Promise.race([internals.stopped.then(() => true), Bun.sleep(1_000).then(() => false)])).toBe(true);
  });

  test("close unlinks the session socket and metadata file before replying", async () => {
    const found = fresh();
    const daemon = inProcess(found, "closemeta");
    const running = daemon.run();
    const sockPath = socketFile(found.data, daemon.key);
    const metaPath = path.join(found.browse, `${daemon.key}.json`);
    expect(await until(() => fs.existsSync(sockPath) && fs.existsSync(metaPath), 5_000)).toBe(true);
    const dirFd = fs.openSync(found.browse, fs.constants.O_RDONLY);
    cleanups.push(() => closeFd(dirFd));
    const fd = connectAt(dirFd, `${daemon.key}.sock`, 5_000);
    const link = await linkOnFd(fd);
    const line = Buffer.from(`${JSON.stringify({ argv: ["close"], options: {}, cwd: found.root, env: {}, stdin: null })}\n`, "utf8");
    const raw = await exchange(link, line, "close", 5);
    expect(JSON.parse(raw.toString("utf8"))).toMatchObject({ exit: 0 });
    expect(fs.existsSync(sockPath)).toBe(false);
    expect(fs.existsSync(metaPath)).toBe(false);
    expect(await running).toBe(0);
  });
});
