import { spawnSync } from "node:child_process";
import { spill, spillFolder } from "../src/browse/daemon/render.ts";
import { openDir, readFile, writeFile } from "../src/scripts/store-fs.ts";
import { browseDir, closeFd, openPrivateFile, O_TRUNC, O_WRONLY } from "../src/browse/paths.ts";
import { openBrowseDir } from "../src/browse/session.ts";
import { endpointKey } from "../src/browse/request.ts";
import { expect, test } from "bun:test";
import { constants, mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { once } from "node:events";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Ctx, pyResolve } from "../src/browse/commands/ctx.ts";
import { fromControl, readControlFile } from "../src/browse/endpoint.ts";
import { linkOnPipe } from "../src/browse/exchange.ts";
import { computerMain } from "../src/computer/cli.ts";
import { call, dataRoot, dataTarget, targetControlFile } from "../src/control.ts";
import { closePath, flock, O_DIRECTORY, openAt, openPath } from "../src/libc.ts";
import { abspath, baseName } from "../src/paths.ts";
import { checkInputs, packagedExecutable, which } from "../src/scripts/build.ts";
import { anchorOf } from "../src/skill-commit.ts";
import { controlFilePath, windowsDataDir } from "../src/socket-folder.ts";
import { readConsent } from "../src/telemetry.ts";
import { windowsProcess, windowsSid } from "../src/windows.ts";
import { canonicalWindowsRoot, controlPipeName, controlPipePaths, PipeSocket, WindowsPipeServer } from "../src/windows-pipe.ts";

const windows = test.skipIf(process.platform !== "win32");
const sid = "S-1-5-21-1-2-3-1001";
const firstSlot = "f".repeat(32);
const nextSlot = "a".repeat(32);
const controlRecord = { pid: process.pid, browser: "/devtools/browser/testing", port: 9222, generation: 8 };

test("Windows uses Ardia's installed and explicit Chromium folder layouts", () => {
  expect(windowsDataDir("C:\\Local", "C:\\Home")).toBe("C:\\Local\\Ardia");
  expect(windowsDataDir("", "C:\\Home")).toBe("C:\\Home\\AppData\\Local\\Ardia");
  expect(controlFilePath("C:\\Local\\Ardia", false, false, true)).toBe("C:\\Local\\Ardia\\User Data\\ArdiaControl.json");
  expect(controlFilePath("\\\\server\\share\\profile", false, true, true)).toBe("\\\\server\\share\\profile\\Chromium\\ArdiaControl.json");
});

test("the pipe key is the first 16 hex digits of the canonical directory SHA-256", () => {
  expect(controlPipeName("\\\\?\\C:\\Profiles\\Test", sid)).toBe("\\\\.\\pipe\\ardia-control-" + sid + "-26e153941a8a21cd");
});

windows("Windows paths preserve drive and UNC roots", () => {
  expect(abspath("C:\\profile\\..\\other")).toBe("C:\\other");
  expect(baseName("\\\\server\\share\\folder\\ArdiaControl.json")).toBe("ArdiaControl.json");
  expect(dataRoot("C:/profiles/Ardia")).toBe("C:\\profiles\\Ardia");
  expect(anchorOf("C:\\.agents\\skills\\ardia", [".agents/skills"])).toEqual(["C:/", [".agents", "skills", "ardia"]]);
});

windows("browse paths resolve drive paths, mixed separators, UNC roots and USERPROFILE", () => {
  const ctx = new Ctx({} as Ctx["state"], {}, "C:\\workspace\\project", {}, null);
  expect(ctx.path("C:\\captures/one/../output.har")).toBe("C:\\captures\\output.har");
  expect(ctx.path("..\\output/image.png")).toBe("C:\\workspace\\output\\image.png");
  expect(ctx.path("C:output.har")).toBe("C:\\workspace\\project\\output.har");
  expect(ctx.path("\\output.har")).toBe("C:\\output.har");
  expect(pyResolve("//server/share/../../")).toBe("\\\\server\\share\\");
  const originalHome = process.env.HOME;
  const originalProfile = process.env.USERPROFILE;
  try {
    delete process.env.HOME;
    process.env.USERPROFILE = "C:\\profile";
    expect(ctx.path("~\\output/image.png")).toBe("C:\\profile\\output\\image.png");
  } finally {
    if (originalHome === undefined) delete process.env.HOME;
    else process.env.HOME = originalHome;
    if (originalProfile === undefined) delete process.env.USERPROFILE;
    else process.env.USERPROFILE = originalProfile;
  }
});

test("recognizes the Windows standalone Bun filesystem for bundled esbuild", () => {
  expect(packagedExecutable("/B:/~BUN/root/ardia.exe")).toBe(true);
});

windows("script inputs honor drive paths, containment, and forbidden data folders", () => {
  const root = mkdtempSync(join(tmpdir(), "ardia-windows-build-"));
  const base = join(root, "project");
  const data = join(base, "data");
  const entry = join(base, "main.ts");
  const inside = join(base, "helper.ts");
  const secret = join(data, "secret.ts");
  const outside = join(root, "outside.ts");
  try {
    mkdirSync(data, { recursive: true });
    for (const file of [entry, inside, secret, outside]) writeFileSync(file, "");
    expect(() => checkInputs([entry, "helper.ts", inside], base, entry, [data])).not.toThrow();
    expect(() => checkInputs([secret], base, entry, [data])).toThrow("it's in Ardia's data folder");
    expect(() => checkInputs([outside], base, entry, [data])).toThrow("imports must stay inside");
    const previous = process.env.PATH;
    try {
      process.env.PATH = `${join(root, "missing")};${base}`;
      writeFileSync(join(base, "esbuild.exe"), "");
      expect(which("esbuild.exe")).toBe(`${base}/esbuild.exe`);
    } finally {
      if (previous === undefined) delete process.env.PATH;
      else process.env.PATH = previous;
    }
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

windows("process lookup finds children started after the first snapshot", async () => {
  expect(windowsProcess(process.pid)?.ppid).toBe(process.ppid);
  const child = Bun.spawn([process.execPath, "-e", "setInterval(() => {}, 1000)"], { stdio: ["ignore", "ignore", "ignore"] });
  try {
    expect(windowsProcess(child.pid)?.ppid).toBe(process.pid);
  } finally {
    child.kill();
    await child.exited;
  }
});

windows("slot discovery uses the canonical root, validates IDs, and bounds the slot file", () => {
  const root = mkdtempSync(join(tmpdir(), "ardia-windows-slots-"));
  try {
    const primary = controlPipeName(canonicalWindowsRoot(root), sid);
    const file = join(root, "ardia.pipes");
    expect(canonicalWindowsRoot(root).startsWith("\\\\?\\")).toBe(true);
    expect(controlPipePaths(root, sid)).toEqual([primary]);
    writeFileSync(file, [firstSlot.toUpperCase(), "../outside", nextSlot].join("\r\n") + "\r\n");
    expect(controlPipePaths(root, sid)).toEqual([primary, primary + "-" + firstSlot, primary + "-" + nextSlot]);
    writeFileSync(file, (firstSlot + "\n").repeat(9));
    expect(controlPipePaths(root, sid)).toEqual([primary]);
    writeFileSync(file, Buffer.from([0xff]));
    expect(controlPipePaths(root, sid)).toEqual([primary]);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

windows("control files use Windows permissions and still require a regular file and a live PID", () => {
  const root = mkdtempSync(join(tmpdir(), "ardia-windows-control-"));
  try {
    const file = join(root, "ArdiaControl.json");
    writeFileSync(file, JSON.stringify(controlRecord), { mode: 0o644 });
    expect(readControlFile(file).pid).toBe(BigInt(process.pid));
    expect(() => readControlFile(root)).toThrow("isn't a regular file");
    const shared = join(root, "shared.json");
    writeFileSync(shared, JSON.stringify(controlRecord));
    share(shared);
    expect(() => readControlFile(shared)).toThrow("others can open it");
    expect(() => readControlFile(file, () => { throw Object.assign(new Error(), { code: "ESRCH" }); })).toThrow();
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

windows("a telemetry consent others can open counts as none", () => {
  const root = mkdtempSync(join(tmpdir(), "ardia-windows-consent-"));
  const file = join(root, "telemetry.json");
  try {
    writeFileSync(file, JSON.stringify({ sharing: true }));
    expect(readConsent(root)?.get("sharing")).toBe(true);
    share(file);
    expect(readConsent(root)).toBeUndefined();
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

windows("Windows file locks contend until the descriptor closes", () => {
  const root = mkdtempSync(join(tmpdir(), "ardia-windows-lock-"));
  try {
    const folder = openPath(root, O_DIRECTORY);
    const first = openAt(folder, "test.lock", constants.O_CREAT | constants.O_RDWR);
    const second = openAt(folder, "test.lock", constants.O_RDWR);
    try {
      expect(flock(first, true, false)).toBe(true);
      expect(flock(second, true, false)).toBe(false);
    } finally {
      closePath(first);
    }
    try {
      expect(flock(second, true, false)).toBe(true);
    } finally {
      closePath(second);
      closePath(folder);
    }
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

windows("computer refresh is silent and other Windows computer commands explain platform support", async () => {
  const output: string[] = [];
  const io = { write: (text: string) => output.push(text), err: (text: string) => output.push(text) } as unknown as Parameters<typeof computerMain>[0];
  expect(await computerMain(io, ["refresh"])).toBe(0);
  expect(output).toEqual([]);
  expect(await computerMain(io, ["setup"])).toBe(2);
  expect(output.join("\n")).toContain("ardia computer is not supported on Windows");
});

windows("case variants share one session but a named scratch target stays separate", () => {
  const root = windowsDataDir();
  const endpoint = { ws: undefined, port: undefined, dataDir: undefined };
  const key = endpointKey(endpoint, root, {});
  expect(endpointKey(endpoint, root.toUpperCase(), {})).toBe(key);
  expect(endpointKey(endpoint, root, { ARDIA_DATA_DIR: root })).not.toBe(key);
});

function share(path: string): void {
  const result = spawnSync("icacls.exe", [path, "/grant", "*S-1-1-0:R"], { windowsHide: true, timeout: 5000 });
  expect(result.status).toBe(0);
}

windows("saved browse output stays in a private folder for this user", () => {
  const root = mkdtempSync(join(tmpdir(), "ardia-spill-"));
  const previous = process.env.TMPDIR;
  try {
    process.env.TMPDIR = root;
    expect(spillFolder()).toBe(join(root, "ardia-browse-output-" + windowsSid()));
    const file = spill("private output");
    if (!file) throw new Error("could not save browse output");
    expect(readFileSync(file, "utf8")).toContain("private output");
    share(spillFolder());
    expect(spill("more output")).toBeNull();
  } finally {
    if (previous === undefined) delete process.env.TMPDIR;
    else process.env.TMPDIR = previous;
    rmSync(root, { recursive: true, force: true });
  }
});

windows("script repair refuses shared records and folders", () => {
  const root = mkdtempSync(join(tmpdir(), "ardia-records-"));
  const base = openPath(root, constants.O_RDONLY | O_DIRECTORY);
  try {
    const dir = openDir(base, "Scripts", true);
    try {
      writeFile(dir, "record", Buffer.from("script"));
      expect(readFile(dir, "record")?.toString()).toBe("script");
      share(join(root, "Scripts", "record"));
      expect(() => readFile(dir, "record")).toThrow("private file");
    } finally {
      closePath(dir);
    }
    share(join(root, "Scripts"));
    expect(() => openDir(base, "Scripts", false)).toThrow("private folder");
  } finally {
    closePath(base);
    rmSync(root, { recursive: true, force: true });
  }
});

windows("private files reject shared ACLs before truncating and private folders reject shared access", () => {
  const root = mkdtempSync(join(tmpdir(), "ardia-private-"));
  const file = join(root, "Browse", "registry");
  try {
    share(root);
    const dir = browseDir(root);
    try {
      closeFd(openPrivateFile("registry", dir));
      writeFileSync(file, "unchanged");
      share(file);
      expect(() => openPrivateFile("registry", dir, O_WRONLY | O_TRUNC)).toThrow();
      expect(readFileSync(file, "utf8")).toBe("unchanged");
    } finally {
      closeFd(dir);
    }
    share(join(root, "Browse"));
    expect(() => browseDir(root)).toThrow("private folder");
    expect(() => openBrowseDir(root)).toThrow("private folder");
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

windows("a shared pipe prefix cannot route an environment-selected call to the installed profile", async () => {
  const local = process.env.LOCALAPPDATA;
  const previous = process.env.ARDIA_DATA_DIR;
  const parent = mkdtempSync(join(tmpdir(), "ardia-shared-root-"));
  const root = join(parent, "Ardia");
  const server = createServer((socket) => {
    socket.on("error", () => {});
    socket.on("data", () => {
      received = true;
      socket.destroy();
    });
  });
  let received = false;
  try {
    process.env.LOCALAPPDATA = parent;
    process.env.ARDIA_DATA_DIR = root;
    mkdirSync(join(root, "Chromium"), { recursive: true });
    writeFileSync(targetControlFile(dataTarget(undefined)), JSON.stringify({ ...controlRecord, pid: process.ppid }));
    const [pipe] = controlPipePaths(root);
    await new Promise<void>((resolve, reject) => server.once("error", reject).listen(pipe, resolve));
    await expect(call(undefined, "tabs", undefined)).rejects.toThrow("unreachable");
    expect(received).toBe(false);
  } finally {
    if (local === undefined) delete process.env.LOCALAPPDATA;
    else process.env.LOCALAPPDATA = local;
    if (previous === undefined) delete process.env.ARDIA_DATA_DIR;
    else process.env.ARDIA_DATA_DIR = previous;
    if (server.listening) await new Promise<void>((resolve) => server.close(() => resolve()));
    rmSync(parent, { recursive: true, force: true });
  }
});

windows("Control calls and DevTools grants use a live named pipe through slot discovery", async () => {
  const root = mkdtempSync(join(tmpdir(), "ardia-windows-live-"));
  const file = controlFilePath(root, false, true);
  mkdirSync(join(root, "Chromium"));
  writeFileSync(file, JSON.stringify(controlRecord));
  writeFileSync(join(root, "ardia.pipes"), firstSlot + "\n");
  const [, slot] = controlPipePaths(root, windowsSid());
  const sockets = new Set<import("node:net").Socket>();
  const server = createServer((socket) => {
    sockets.add(socket);
    socket.once("close", () => sockets.delete(socket));
    let buffer = "";
    socket.setEncoding("utf8");
    socket.on("data", (data: string) => {
      buffer += data;
      for (let at = buffer.indexOf("\n"); at !== -1; at = buffer.indexOf("\n")) {
        const request = JSON.parse(buffer.slice(0, at));
        buffer = buffer.slice(at + 1);
        const result = request.method === "hello" ? { app: "Ardia", protocol: 4 }
          : request.method === "control.devtoolsEndpoint" ? { port: 9222, token: "test-grant-token-12345", generation: 8 } : "round trip";
        socket.write(JSON.stringify({ id: request.id, result }) + "\n");
      }
    });
  });
  try {
    await new Promise<void>((resolve, reject) => server.once("error", reject).listen(slot as string, resolve));
    expect(await call(root, "tabs", undefined)).toBe("round trip");
    const endpoint = await fromControl(file, null, undefined, undefined, root);
    expect(endpoint.control).toBe(slot as string);
    expect(endpoint.ws).toContain("token=test-grant-token-12345");
  } finally {
    for (const socket of sockets) socket.destroy();
    await new Promise<void>((resolve) => server.close(() => resolve()));
    rmSync(root, { recursive: true, force: true });
  }
});

windows("the browse transport round-trips a framed response via the owner-only listener", async () => {
  const pipe = "\\\\.\\pipe\\ardia-browse-test-" + process.pid;
  const server = new WindowsPipeServer(pipe, (socket) => {
    socket.on("data", () => socket.write("answer\n"));
    socket.on("end", () => socket.destroy());
  }, (error) => { throw error; });
  const link = await linkOnPipe(pipe, performance.now() + 1000);
  try {
    link.send(Buffer.from("request\n"));
    for (let i = 0; link.got.size === 0 && i < 50; i += 1) await Bun.sleep(10);
    expect(Buffer.concat(link.got.chunks).toString()).toBe("answer\n");
  } finally {
    link.destroy();
    server.close();
  }
});

windows("two clients can connect before the listener handles the first one", async () => {
  const pipe = "\\\\.\\pipe\\ardia-browse-pair-" + process.pid;
  const accepted = new Set<PipeSocket>();
  const server = new WindowsPipeServer(pipe, (socket) => {
    accepted.add(socket);
    socket.write("accepted");
  }, (error) => { throw error; });
  const clients = [new PipeSocket(pipe), new PipeSocket(pipe)];
  try {
    await Promise.all(clients.map(async (client) => {
      const [payload] = await once(client, "data");
      expect(String(payload)).toBe("accepted");
    }));
    expect(accepted.size).toBe(2);
  } finally {
    for (const client of clients) client.destroy();
    for (const socket of accepted) socket.destroy();
    server.close();
  }
});

test("an explicit installed Windows profile uses User Data, including case and separator variants", () => {
  const local = process.env.LOCALAPPDATA;
  try {
    process.env.LOCALAPPDATA = "C:\\Example\\Local";
    expect(controlFilePath("c:/example/local/ARDIA/.", false, true, true)).toBe("c:\\example\\local\\ARDIA\\User Data\\ArdiaControl.json");
    expect(controlFilePath(windowsDataDir(), false, true, true, true)).toContain("\\Chromium\\");
    expect(controlFilePath("C:\\Example\\Local\\Ardia Test", false, true, true)).toContain("\\Chromium\\");
  } finally {
    if (local === undefined) delete process.env.LOCALAPPDATA;
    else process.env.LOCALAPPDATA = local;
  }
});

test("all readers distinguish ARDIA_DATA_DIR from an explicit flag for the same folder", () => {
  const previous = process.env.ARDIA_DATA_DIR;
  const local = process.env.LOCALAPPDATA;
  try {
    process.env.LOCALAPPDATA = "C:\\Example\\Local";
    process.env.ARDIA_DATA_DIR = windowsDataDir();
    expect(dataTarget(undefined).fromEnv).toBe(true);
    expect(dataTarget(windowsDataDir()).fromEnv).toBe(false);
    if (process.platform === "win32") {
      expect(targetControlFile(dataTarget(undefined))).toBe(join(windowsDataDir(), "Chromium", "ArdiaControl.json"));
      expect(targetControlFile(dataTarget(windowsDataDir()))).toBe(join(windowsDataDir(), "User Data", "ArdiaControl.json"));
    }
    delete process.env.ARDIA_DATA_DIR;
    expect(dataTarget(undefined).fromEnv).toBe(false);
  } finally {
    if (local === undefined) delete process.env.LOCALAPPDATA;
    else process.env.LOCALAPPDATA = local;
    if (previous === undefined) delete process.env.ARDIA_DATA_DIR;
    else process.env.ARDIA_DATA_DIR = previous;
  }
});

windows("agent sessions survive exited shell wrappers while terminal sessions keep launchers separate", async () => {
  const { deriveAutoSession, agentSalt } = await import("../src/browse/session.ts");
  const rows = new Map([[42, { pid: 42, ppid: 1, started: "100", name: "node.exe" }]]);
  const id = (parent: number, env: NodeJS.ProcessEnv) => deriveAutoSession(process.cwd(), rows, parent, agentSalt(env));
  for (const key of ["CODEX_THREAD_ID", "ANTIGRAVITY_CONVERSATION_ID", "CLAUDE_CODE_SESSION_ID", "ARDIA_AGENT_ID"]) {
    expect(id(42, { [key]: "first" })).toBe(id(43, { [key]: "first" }));
    expect(id(42, { [key]: "first" })).not.toBe(id(42, { [key]: "second" }));
  }
  expect(id(42, { WT_SESSION: "pane" })).not.toBe(id(43, { WT_SESSION: "pane" }));
});

windows("browser runs are identified by the Windows process creation time", async () => {
  const { processStart } = await import("../src/browse/state/state.ts");
  const start = processStart(process.pid);
  expect(start).toMatch(/^\d+$/u);
  expect(windowsProcess(process.pid)?.started).toBe(start);
});
