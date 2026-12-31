import { afterEach, describe, expect, spyOn, test } from "bun:test";
import "./libc-loaded.ts";
import { spawn, spawnSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import { EventEmitter, once } from "node:events";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, statSync, symlinkSync, writeFileSync } from "node:fs";
import { Duplex } from "node:stream";
import { dlopen, ptr } from "bun:ffi";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { helpFor } from "../src/argparse-env.ts";
import { type ArdiaProcess, isCommand, windowsSeen } from "../src/browser-process.ts";
import { browseDir, closeFd, openPrivateFile } from "../src/browse/paths.ts";
import { type AppTabState, appCall, connectFailure, NotConnected, resetControlPool, SocketFull } from "../src/browse/state/apptabs.ts";
import { openLink } from "../src/browse/state/controllink.ts";
import { call } from "../src/control.ts";
import { noRoom, SOCKET_FULL } from "../src/full-socket.ts";
import { Decider } from "../src/hooks/decide.ts";
import { hooksInstall, hooksList, hooksUninstall } from "../src/hooks/commands.ts";
import { type Hook, hookFrom } from "../src/hooks/model.ts";
import { HookRunner } from "../src/hooks/runner.ts";
import type { JsonObject } from "../src/json.ts";
import { listing, openFolder, runRequest, siteOfStem, siteStem } from "../src/notes-files.ts";
import { commandStarted, HelperUntracked, type Reporter, run, RunCancelled, RunTimedOut, spawnGroup, SpawnFailed } from "../src/proc/group.ts";
import { controlFilePath, firstAccepting } from "../src/socket-folder.ts";
import { connectStream, StreamConnection } from "../src/stream.ts";
import { pyResolve } from "../src/browse/commands/ctx.ts";
import { ControlMissing, fromControl } from "../src/browse/endpoint.ts";
import { encodePng, Image } from "../src/browse/media/png.ts";
import { endpointKey } from "../src/browse/request.ts";
import { HISTORY_ARGUMENT } from "../src/flush-argument.ts";
import { readDisplayImage } from "../src/mcp/server.ts";
import type { DisplayRef } from "../src/mcp/tools.ts";
import { windowsLaunch, windowsProgram } from "../src/proc/program.ts";
import { decodeJson } from "../src/util/json-decode.ts";
import { defaultCliHome } from "../src/usage.ts";
import { canonicalDestination, INVALID_HANDLE, type NamedProcess, ownerOnlyPipe, privateWindows, systemProgram, wide, win32Api, windowsFold, WindowsJob, withWindowsMutex } from "../src/windows.ts";
import { browsePipeName, controlPipePaths, PipeSocket, WindowsPipeServer } from "../src/windows-pipe.ts";

const windows = test.skipIf(process.platform !== "win32");
const SOURCE = join(import.meta.dir, "..", "src");
const cleanups: (() => void)[] = [];

afterEach(() => {
  resetControlPool();
  for (const clean of cleanups.splice(0).reverse()) clean();
});

function scratch(name: string): string {
  const root = realpathSync.native(mkdtempSync(join(tmpdir(), `ardia-${name}-`)));
  cleanups.push(() => rmSync(root, { recursive: true, force: true, maxRetries: 10, retryDelay: 50 }));
  return root;
}

const object = (value: unknown) => decodeJson(JSON.stringify(value)) as JsonObject;
const memoryLog = () => {
  const lines: string[] = [];
  return { lines, write: (line: string) => void lines.push(line), close: () => {} };
};
const BUN = process.execPath;

describe("whether Ardia is running on Windows", () => {
  const browser: NamedProcess = { pid: 900_001, path: "C:\\Programs\\Ardia\\Ardia.exe", uptime: 5 };
  const cli: NamedProcess = { pid: 900_002, path: "C:\\Store\\cli\\2\\bin\\ardia.exe", uptime: 1 };
  const launcher: NamedProcess = { pid: 900_003, path: "C:\\Users\\me\\.local\\bin\\ardia.exe", uptime: 1 };
  const files = new Set(["C:\\Store\\cli\\2\\libexec\\esbuild.exe", "C:\\Users\\me\\.local\\bin\\ardia.cmd"]);
  const command = (path: string) => isCommand(path, (file) => files.has(file), "C:\\Other\\ardia.exe");
  const seen = (named: NamedProcess[], detailed: ArdiaProcess[] | null) => windowsSeen(named, undefined, Number.POSITIVE_INFINITY, () => detailed, command);

  test("another ardia command or its launcher isn't the browser", () => {
    expect(seen([cli, launcher], [{ pid: cli.pid, uptime: 1, launch: "ardia.exe mcp" }])).toEqual({ running: false });
    expect(isCommand("c:\\other\\ARDIA.exe", () => false, "C:\\Other\\ardia.exe")).toBe(true);
    expect(seen([browser, cli], [{ pid: browser.pid, uptime: 5, launch: "Ardia.exe" }, { pid: cli.pid, uptime: 1, launch: "ardia.exe mcp" }])).toEqual({ running: true, uptime: 5 });
  });

  test("a process query that times out keeps the browser the native lookup found", () => {
    expect(seen([browser, cli], null)).toEqual({ running: true, uptime: null });
    expect(seen([browser], [])).toEqual({ running: true, uptime: null });
    expect(seen([{ ...browser, path: "" }], null)).toEqual({ running: true, uptime: null });
  });

  test("an Ardia that has run for long needs no process query", () => {
    const asked = () => { throw new Error("asked"); };
    expect(windowsSeen([{ ...browser, uptime: 500 }], undefined, 60, asked, command)).toEqual({ running: true, uptime: 500 });
  });
});

describe("the start of a command inside its job", () => {
  const helper = () => new EventEmitter() as EventEmitter & Reporter;
  const settled = (started: Promise<void>) => started.then(() => "started", (error: unknown) => error);

  test("a started command and one that couldn't start are told apart", async () => {
    const good = helper();
    const started = settled(commandStarted(good, 5));
    good.emit("message", { started: true });
    expect(await started).toBe("started");
    const bad = helper();
    const failed = settled(commandStarted(bad, 5));
    bad.emit("message", { failed: "ENOENT" });
    expect(await failed).toMatchObject({ code: "ENOENT", errno: 2 });
    const gone = helper();
    const ended = settled(commandStarted(gone, 5));
    gone.emit("exit", 1, null);
    expect(await ended).toBeInstanceOf(HelperUntracked);
  });

  test("a late or cancelled start settles once and stops listening", async () => {
    const late = helper();
    const outcome = settled(commandStarted(late, 0.01));
    expect(await outcome).toBeInstanceOf(RunTimedOut);
    expect(late.listenerCount("message") + late.listenerCount("exit")).toBe(0);
    late.emit("message", { started: true });
    const stopping = helper();
    const abort = new AbortController();
    const cancelled = settled(commandStarted(stopping, 5, abort.signal));
    abort.abort();
    expect(await cancelled).toBeInstanceOf(RunCancelled);
    expect(stopping.listenerCount("message") + stopping.listenerCount("exit")).toBe(0);
  });
});

describe("busy and missing pipes", () => {
  test("only a busy pipe counts as full, and it outranks a missing one", async () => {
    const coded = (code: string) => Object.assign(new Error(code), { code });
    expect(noRoom(coded("EBUSY"))).toBe(true);
    for (const code of ["ENOENT", "EACCES", "EIO"]) expect(noRoom(coded(code))).toBe(false);
    expect(connectFailure(coded("EBUSY"))).toBeInstanceOf(SocketFull);
    for (const order of [["missing", "busy"], ["busy", "missing"]] as const) {
      const failed = firstAccepting(order, async (name) => { throw new Error(name); }, () => true, (error) => (error as Error).message === "busy");
      await expect(failed).rejects.toThrow("busy");
    }
    await expect(firstAccepting(["first", "second"], async (name) => { throw new Error(name); }, () => true)).rejects.toThrow("first");
  });

  function busyPipe(file: string): () => void {
    const handle = ownerOnlyPipe(file, true);
    expect(handle).not.toBe(INVALID_HANDLE);
    const client = new PipeSocket(file);
    client.on("error", () => {});
    let open = true;
    const free = () => {
      if (!open) return;
      open = false;
      client.destroy();
      win32Api().CloseHandle(handle);
    };
    cleanups.push(free);
    return free;
  }

  async function rootWithSlot(): Promise<{ root: string; primary: string; slot: string; state: AppTabState }> {
    const root = scratch("busy");
    writeFileSync(join(root, "ardia.pipes"), `${"f".repeat(32)}\n`);
    const [primary, slot] = controlPipePaths(root) as [string, string];
    const state: AppTabState = {
      endpoint: { ws: "ws://unused", source: "--port 1", explicit: true, instance: "test", control: primary, servedBy: null } as unknown as AppTabState["endpoint"],
      caller: null,
      dataDir: root,
      targetInfos: new Map(),
      appTabs: new Map(),
      appGenerations: new Map(),
    };
    return { root, primary, slot, state };
  }

  for (const which of ["primary", "slot"] as const) {
    windows(`every control client says the pipes are busy when only the ${which} exists and is busy`, async () => {
      const found = await rootWithSlot();
      busyPipe(found[which]);
      await Bun.sleep(50);
      const [direct, stream, app, link] = await Promise.all([
        call(found.root, "tabs", undefined).catch((error: unknown) => error),
        connectStream([found.primary, found.slot], null, undefined, undefined, undefined, found.root).catch((error: unknown) => error),
        appCall(found.state, "tabs", null, 5).catch((error: unknown) => error),
        openLink(found.state).catch((error: unknown) => error),
      ]);
      expect(direct).toMatchObject({ failure: { message: SOCKET_FULL, sent: false } });
      expect((stream as Error).message).toBe(SOCKET_FULL);
      expect(app).toBeInstanceOf(SocketFull);
      expect(link).toBeInstanceOf(SocketFull);
    }, 20_000);
  }

  windows("a call waits for a busy pipe to free up and is sent once", async () => {
    const { slot, state } = await rootWithSlot();
    const free = busyPipe(slot);
    const asked: string[] = [];
    const freed = Bun.sleep(300).then(() => {
      free();
      const server = new WindowsPipeServer(slot, (socket) => {
        let buffer = "";
        socket.on("error", () => {});
        socket.on("data", (chunk: Buffer) => {
          buffer += chunk.toString("utf8");
          for (let at = buffer.indexOf("\n"); at >= 0; at = buffer.indexOf("\n")) {
            const request = JSON.parse(buffer.slice(0, at)) as { id: number; method: string };
            buffer = buffer.slice(at + 1);
            asked.push(request.method);
            socket.write(`${JSON.stringify({ id: request.id, result: request.method === "hello" ? { app: "Ardia", protocol: 4 } : "done" })}\n`);
          }
        });
      }, () => {});
      cleanups.push(() => server.close());
    });
    expect(await appCall(state, "close_tab", null, 5)).toBe("done");
    await freed;
    expect(asked).toEqual(["hello", "close_tab"]);
  }, 20_000);
});

describe("site notes in Windows file names", () => {
  const sites = ["docs.example", "docs.example:8443", "[::1]", "[::1]:8443", "aux.example", "con.example", "nul.example", "aux", "com1.example:80", "auxiliary.example", "com10.example"];

  test("every site has its own legal name that reads back", () => {
    const stems = sites.map((site) => siteStem(site, true));
    expect(new Set(stems.map((stem) => stem.toLowerCase())).size).toBe(sites.length);
    for (const [index, stem] of stems.entries()) {
      expect(stem).not.toMatch(/[<>:"/\\|?*]|[. ]$/u);
      expect(stem).not.toMatch(/^(?:con|prn|aux|nul|com[1-9]|lpt[1-9])(?:\.|$)/iu);
      expect(siteOfStem(stem, true)).toBe(sites[index] as string);
    }
    for (const stem of ["%", "%6", "docs%2Eexample", "aux.example"]) expect(siteOfStem(stem, true)).toBeNull();
    expect(siteStem("aux.example:80", false)).toBe("aux.example:80");
  });

  test("notes and approvals stay separate per port and leave nothing behind when removed", () => {
    const root = scratch("notes");
    for (const site of sites) runRequest(root, { action: "set", site, text: `about ${site}` }, null);
    runRequest(root, { action: "approve", site: "docs.example:8443", text: null }, null, () => true);
    const rows = runRequest(root, { action: "list", site: null, text: null }, null).data as { notes: { site: string; status: string }[] };
    expect(rows.notes.map((row) => row.site).sort()).toEqual([...sites].sort());
    expect(rows.notes.filter((row) => row.status === "active").map((row) => row.site)).toEqual(["docs.example:8443"]);
    for (const site of sites) {
      expect(runRequest(root, { action: "get", site, text: null }, null).data).toMatchObject({ notes: `about ${site}\n` });
      runRequest(root, { action: "rm", site, text: null }, null);
    }
    expect(readdirSync(join(root, "Notes")).filter((name) => name !== ".ardia-directory.lock")).toEqual([]);
  });

  test("a note that can't be saved leaves no temporary file and keeps the approval it had", () => {
    const root = scratch("notes-failed");
    const folder = openFolder(root, true) as number;
    closeFd(folder);
    mkdirSync(join(root, "Notes", `${siteStem("blocked.example")}.md`));
    expect(() => runRequest(root, { action: "set", site: "blocked.example", text: "x" }, null)).toThrow();
    expect(readdirSync(join(root, "Notes")).filter((name) => name !== ".ardia-directory.lock")).toEqual(["blocked.example.md"]);
    const again = openFolder(root, false) as number;
    expect(listing(again)).toEqual([]);
    closeFd(again);
  });
});

describe("one lock per skill folder", () => {
  test("a folder and its alias name one destination before it exists", () => {
    const root = scratch("alias");
    mkdirSync(join(root, "real"));
    symlinkSync(join(root, "real"), join(root, "alias"), "junction");
    const wanted = join(root, "real", "skills", "ardia");
    expect(canonicalDestination(join(root, "alias", "skills", "ardia"))).toBe(wanted);
    expect(canonicalDestination(wanted)).toBe(wanted);
    mkdirSync(wanted, { recursive: true });
    expect(canonicalDestination(join(root, "alias", "skills", "ardia"))).toBe(wanted);
  });

  windows("a writer through the junction waits for the writer in the folder", async () => {
    const root = scratch("junction");
    mkdirSync(join(root, "real"));
    symlinkSync(join(root, "real"), join(root, "alias"), "junction");
    const note = join(root, "released");
    const holder = spawn(BUN, ["-e", `
      const { withWindowsMutex } = await import(${JSON.stringify(join(SOURCE, "windows.ts"))});
      withWindowsMutex(${JSON.stringify(join(root, "alias", "skills", "ardia"))}, () => {
        require("node:fs").writeSync(1, "held");
        Bun.sleepSync(600);
        require("node:fs").writeFileSync(${JSON.stringify(note)}, "");
      });
    `], { stdio: ["ignore", "pipe", "inherit"], windowsHide: true });
    await once(holder.stdout, "data");
    let releasedFirst = false;
    withWindowsMutex(join(root, "real", "skills", "ardia"), () => {
      releasedFirst = existsSync(note);
    });
    expect(releasedFirst).toBe(true);
  }, 20_000);
});

describe("Windows help and folders", () => {
  test("hooks help offers ardia hooks run and no macOS service", () => {
    for (const spec of ["ardia hooks", "ardia hooks install", "ardia hooks list", "ardia hooks run", "ardia hooks uninstall"]) {
      const help = helpFor(spec, { linux: false, windows: true, columns: 100 });
      expect(help).not.toMatch(/LaunchAgent|~\/Library|launchctl/u);
      expect(helpFor(spec, { linux: false, windows: false, columns: 100 })).not.toContain("Windows");
    }
    expect(helpFor("ardia hooks install", { linux: false, windows: true, columns: 100 })).toContain("ardia hooks run");
  });

  test("the command keeps its state in LOCALAPPDATA", () => {
    const local = process.env["LOCALAPPDATA"];
    process.env["LOCALAPPDATA"] = "C:\\Local";
    try {
      expect(defaultCliHome(false, true).replaceAll("/", "\\")).toBe("C:\\Local\\Ardia\\CLI");
    } finally {
      if (local === undefined) delete process.env["LOCALAPPDATA"];
      else process.env["LOCALAPPDATA"] = local;
    }
  });

  windows("hooks install, list and uninstall point to ardia hooks run", async () => {
    const said: string[] = [];
    const io = { out: (text: string) => said.push(text), err: (text: string) => said.push(text) } as unknown as Parameters<typeof hooksInstall>[0];
    const refused = () => Promise.reject(new Error("a macOS tool ran"));
    expect(await hooksInstall(io, undefined, refused, refused)).toBe(1);
    expect(await hooksUninstall(io, undefined, refused, refused)).toBe(0);
    expect(await hooksList(io, scratch("hooks"), false, refused, refused)).toBe(0);
    expect(said.filter((line) => line.includes("`ardia hooks run`"))).toHaveLength(3);
    expect(said.join("\n")).not.toContain("LaunchAgent");
  });
});

windows("private files and folders belong to this user from the start, and a refused one isn't left behind", () => {
  const root = scratch("owner");
  const dir = browseDir(root);
  try {
    expect(privateWindows(dir)).toBe(true);
    const { O_CREAT, O_EXCL, O_RDWR } = require("node:fs").constants as Record<string, number>;
    const flags = (O_CREAT as number) | (O_EXCL as number) | (O_RDWR as number);
    const fd = openPrivateFile("state", dir, flags);
    expect(privateWindows(fd)).toBe(true);
    closeFd(fd);
    expect(() => openPrivateFile("state", dir, flags)).toThrow("EEXIST");
  } finally {
    closeFd(dir);
  }
});

windows("an elevated program whose files would belong to Administrators still owns its private ones", () => {
  const root = scratch("elevated");
  const program = `
    const { dlopen, ptr } = await import("bun:ffi");
    const { constants, writeFileSync } = await import("node:fs");
    const { openPath, O_DIRECTORY } = await import(${JSON.stringify(join(SOURCE, "libc.ts"))});
    const { browseDir, openPrivateFile } = await import(${JSON.stringify(join(SOURCE, "browse", "paths.ts"))});
    const { privateWindows, wide } = await import(${JSON.stringify(join(SOURCE, "windows.ts"))});
    const security = dlopen("advapi32.dll", {
      OpenProcessToken: { args: ["u64", "u32", "ptr"], returns: "bool" },
      ConvertStringSidToSidW: { args: ["ptr", "ptr"], returns: "bool" },
      SetTokenInformation: { args: ["u64", "u32", "ptr", "u32"], returns: "bool" },
    }).symbols;
    const token = Buffer.alloc(8);
    const administrators = Buffer.alloc(8);
    security.OpenProcessToken(0xffffffffffffffffn, 0x88, ptr(token));
    security.ConvertStringSidToSidW(ptr(wide("S-1-5-32-544")), ptr(administrators));
    if (!security.SetTokenInformation(token.readBigUInt64LE(), 4, ptr(administrators), 8)) {
      console.log("not elevated");
      process.exit(0);
    }
    const root = ${JSON.stringify(root)};
    writeFileSync(root + "\\\\ordinary", "");
    const plain = openPath(root + "\\\\ordinary", constants.O_RDONLY);
    const ordinary = [privateWindows(plain), privateWindows(plain, true)].join();
    const dir = browseDir(root);
    const file = openPrivateFile("state", dir, constants.O_CREAT | constants.O_EXCL | constants.O_RDWR);
    console.log(ordinary, privateWindows(dir), privateWindows(file));
  `;
  const ran = spawnSync(BUN, ["-e", program], { encoding: "utf8", windowsHide: true, timeout: 20_000 });
  expect(ran.stderr).toBe("");
  expect(["false,true true true", "not elevated"]).toContain(ran.stdout.trim());
  if (process.env["GITHUB_ACTIONS"]) expect(ran.stdout.trim()).toBe("false,true true true");
}, 30_000);

describe("commands started on Windows", () => {
  windows("a missing program is a startup error, and one that ran keeps its status and output", async () => {
    const missing = await run([join(scratch("missing"), "nothing.exe")], { timeout: 20 }).catch((error: unknown) => error);
    expect(missing).toBeInstanceOf(SpawnFailed);
    expect((missing as SpawnFailed).code).toBe("ENOENT");
    const code = "process.stdout.write(String(process.env.NODE_CHANNEL_FD)); process.stderr.write('err'); process.exit(1)";
    for (let index = 0; index < 5; index += 1) {
      const ran = await run([BUN, "-e", code], { timeout: 20 });
      expect([ran.code, ran.stdout.toString(), ran.stderr.toString()]).toEqual([1, "undefined", "err"]);
    }
    const echoed = await run([BUN, "-e", "process.stdout.write(require('node:fs').readFileSync(0))"], { timeout: 20, input: Buffer.from("given") });
    expect(echoed.stdout.toString()).toBe("given");
  }, 60_000);

  windows("npm is found the way a terminal finds it", async () => {
    const ran = await run(["npm", "--version"], { timeout: 30 });
    expect(ran.stdout.toString()).toMatch(/^\d+\.\d+\.\d+/u);
  }, 40_000);

  const marking = (name: string): { file: string; program: string[] } => {
    const file = join(scratch(name), "ran");
    return { file, program: [BUN, "-e", `require("node:fs").writeFileSync(${JSON.stringify(file)}, ""); setInterval(() => {}, 1000)`] };
  };

  windows("stopping a hook while its helper starts cancels the program", async () => {
    const { file, program } = marking("stopped");
    const log = memoryLog();
    const runner = new HookRunner(hookFrom(object({ name: "slow", on: ["tab.opened"], run: program })) as Hook, log, true);
    runner.offer(object({ event: "tab.opened", data: {} }));
    await Bun.sleep(0);
    const began = performance.now();
    await runner.stop();
    expect(performance.now() - began).toBeLessThan(2500);
    await Bun.sleep(1000);
    expect(existsSync(file)).toBe(false);
    expect(runner.done).toBe(true);
    expect(log.lines).toEqual([]);
  }, 20_000);

  windows("the helper's start counts toward a decision's deadline", async () => {
    const { file, program } = marking("decided");
    const neverReports = spyOn(WindowsJob.prototype, "assign").mockImplementation(() => true);
    cleanups.push(() => neverReports.mockRestore());
    let listened = false;
    const starting = spawnGroup(program, { startWithin: 0.05 }, () => { listened = true; });
    await expect(starting).rejects.toBeInstanceOf(RunTimedOut);
    expect(listened).toBe(false);
    const log = memoryLog();
    const hook = hookFrom(object({ name: "late", on: "link.opening", run: program })) as Hook;
    const decider = new Decider(log);
    const answers: unknown[] = [];
    const began = performance.now();
    decider.handle(object({ decide: "d", event: "link.opening", hook: "late", revision: "r", deadline: 50, data: {} }), new Map([["late", ["r", hook]]]), { answer: async (_id, answer) => answers.push(answer) > 0 });
    await decider.running.get("d")?.done;
    expect(performance.now() - began).toBeLessThan(1500);
    expect(log.lines).toEqual(["hook late: no answer in 50 ms; Ardia used its default"]);
    expect(answers).toEqual([]);
    await Bun.sleep(1000);
    expect(existsSync(file)).toBe(false);
  }, 20_000);
});

describe("review findings", () => {
  const NAMED = "C:\\Tools\\git.exe";

  test("a bare program name is looked up only in absolute PATH folders", () => {
    const files = new Set([NAMED, "C:\\Node\\npm.cmd", ".\\git.exe", "git.exe", "bin\\git.exe", "\\git.exe", "C:git.exe"]);
    const find = (name: string, search: string) => windowsProgram(name, search, (file) => files.has(file));
    expect(find("git", ";.;bin;C:;\\;\"C:\\Tools\";C:\\Node")).toBe(NAMED);
    expect(find("npm", "C:\\Tools;C:\\Node")).toBe("C:\\Node\\npm.cmd");
    expect(find("git.exe", "C:\\Tools")).toBe(NAMED);
    expect(find("git", ";.;bin;C:;\\")).toBeNull();
    expect(find("C:\\Other\\tool.exe", "")).toBe("C:\\Other\\tool.exe");
    for (const unix of ["/usr/bin/git", "/usr/bin/security"]) expect(windowsProgram(unix, "C:\\Tools", () => true)).toBeNull();
  });

  test("a batch file is started through cmd.exe with every argument quoted", () => {
    const launch = (args: string[]) => windowsLaunch("npm", args, () => "C:\\Node js\\npm.cmd");
    expect(launch(["view", "a b", "x&y", 'say "hi"', "%PATH%", "", "end\\"])).toMatchObject({
      file: systemProgram("cmd.exe"),
      args: ["/e:ON", "/v:OFF", "/d", "/c", '""C:\\Node js\\npm.cmd" view "a b" "x&y" "say ""hi""" "%%cd:~,%PATH%%cd:~,%" "" "end\\\\""'],
      verbatim: true,
    });
    for (const argument of ["a\nb", "a\0b"]) expect(launch([argument])).toBeNull();
    expect(windowsLaunch("git", ["a b"], () => "C:\\git.exe")).toEqual({ file: "C:\\git.exe", args: ["a b"], verbatim: false });
  });

  windows("a batch file in a folder named like a variable runs from that folder", async () => {
    const root = scratch("percent");
    const folder = join(root, "%USERNAME% 100%");
    mkdirSync(folder);
    writeFileSync(join(folder, "tool.cmd"), "@echo right %~1\r\n");
    const ran = await run([join(folder, "tool.cmd"), "%USERNAME%"], { timeout: 20 });
    expect([ran.code, ran.stdout.toString().trim()]).toEqual([0, "right %USERNAME%"]);
  }, 30_000);

  windows("a program that can't be read doesn't end the search", () => {
    const root = scratch("unreadable");
    const [broken, working] = [join(root, "broken"), join(root, "working")];
    mkdirSync(broken);
    mkdirSync(working);
    symlinkSync(join(broken, "tool.exe"), join(broken, "tool.exe"), "file");
    copyFileSync(BUN, join(working, "tool.exe"));
    expect(() => statSync(join(broken, "tool.exe"), { throwIfNoEntry: false })).toThrow();
    expect(windowsProgram("tool", `${broken};${working}`)).toBe(join(working, "tool.exe"));
    expect(windowsProgram("tool", broken)).toBeNull();
  });

  windows("a Store app's alias is found", () => {
    const root = scratch("alias-app");
    const alias = join(root, "tool.exe");
    writeFileSync(alias, "");
    const strings = Buffer.from(["Some.Package_1", "Some.Package_1!App", "C:\\Nowhere\\tool.exe", "0", ""].join("\0"), "utf16le");
    const reparse = Buffer.alloc(12 + strings.length);
    reparse.writeUInt32LE(0x8000001b, 0);
    reparse.writeUInt16LE(4 + strings.length, 4);
    reparse.writeUInt32LE(3, 8);
    strings.copy(reparse, 12);
    const api = dlopen("kernel32.dll", { DeviceIoControl: { args: ["u64", "u32", "ptr", "u32", "ptr", "u32", "ptr", "ptr"], returns: "bool" } }).symbols;
    const handle = win32Api().CreateFileW(ptr(wide(alias)), 0x40000000, 7, null, 3, 0x02200000, 0n);
    expect(handle).not.toBe(INVALID_HANDLE);
    const made = api.DeviceIoControl(handle, 0x900a4, ptr(reparse), reparse.length, null, 0, ptr(Buffer.alloc(4)), null);
    win32Api().CloseHandle(handle);
    expect(made).toBe(true);
    expect(() => statSync(alias)).toThrow();
    expect(windowsProgram("tool", root)).toBe(alias);
  });

  windows("system programs come from the folder Windows reports, not from the environment", () => {
    const program = `
      const { systemProgram } = await import(${JSON.stringify(join(SOURCE, "windows.ts"))});
      const { windowsLaunch } = await import(${JSON.stringify(join(SOURCE, "proc", "program.ts"))});
      console.log(JSON.stringify([systemProgram("cmd.exe"), windowsLaunch("x", [], () => "C:\\\\x.cmd").file]));
    `;
    const env = { ...Object.fromEntries(Object.entries(process.env).filter(([name]) => name.toUpperCase() !== "SYSTEMROOT")), SystemRoot: scratch("root") };
    const ran = spawnSync(BUN, ["-e", program], { encoding: "utf8", windowsHide: true, timeout: 20_000, env });
    const [system, shell] = JSON.parse(ran.stdout) as [string, string];
    expect(existsSync(system)).toBe(true);
    expect(shell).toBe(system);
    expect(system.toLowerCase()).toBe(join(process.env["SystemRoot"] as string, "System32", "cmd.exe").toLowerCase());
  }, 30_000);

  test("no source names the Windows folder itself", () => {
    const named = (readdirSync(SOURCE, { recursive: true }) as string[]).filter((file) => file.endsWith(".ts") && file !== "windows.ts" && /C:\\\\Windows|"SystemRoot"/iu.test(readFileSync(join(SOURCE, file), "utf8")));
    expect(named).toEqual([]);
  });

  windows("a batch file gets its arguments unchanged and runs nothing hidden in them", async () => {
    const root = scratch("batch file");
    const echo = join(root, "echo.js");
    writeFileSync(echo, "console.log(JSON.stringify(process.argv.slice(2)))");
    const batch = join(root, "echo args.cmd");
    writeFileSync(batch, `@"${BUN}" "${echo}" %*\r\n`);
    const planted = join(root, "planted");
    const args = ["a b", "%USERNAME%", 'say "hi"', "", "x&y|z", "^caret", "!bang!", "end\\", "caf\u00e9", `" & echo planted> "${planted}" & "`, "(1)"];
    const ran = await run([batch, ...args], { timeout: 20 });
    expect(JSON.parse(ran.stdout.toString())).toEqual(args);
    expect(existsSync(planted)).toBe(false);
  }, 30_000);

  windows("a git.exe or npm.cmd planted in the working folder never runs", async () => {
    const root = scratch("planted");
    copyFileSync(BUN, join(root, "git.exe"));
    copyFileSync(BUN, join(root, "npm.exe"));
    writeFileSync(join(root, "package.json"), JSON.stringify({ scripts: { "rev-parse": "echo planted" } }));
    expect(spawnSync(join(root, "git.exe"), ["rev-parse", "--show-toplevel"], { cwd: root, encoding: "utf8", windowsHide: true, timeout: 20_000 }).stdout).toContain("planted");
    writeFileSync(join(root, "npm.cmd"), "@echo planted\r\n");
    const program = `
      const { worktreeRoot } = await import(${JSON.stringify(join(SOURCE, "browse", "session.ts"))});
      const { run } = await import(${JSON.stringify(join(SOURCE, "proc", "group.ts"))});
      const failed = await run(["npm", "--version"], { timeout: 20 }).then((ran) => ran.stdout.toString(), (error) => error.code);
      console.log(JSON.stringify([worktreeRoot(process.cwd()), failed]));
    `;
    for (const search of ["", ".", ";"]) {
      const env = Object.fromEntries(Object.entries(process.env).filter(([name]) => name.toUpperCase() !== "PATH"));
      const ran = spawnSync(BUN, ["-e", program], { cwd: root, encoding: "utf8", windowsHide: true, timeout: 30_000, env: { ...env, PATH: search } });
      expect(ran.stderr).toBe("");
      expect(JSON.parse(ran.stdout)).toEqual([root, "ENOENT"]);
    }
  }, 60_000);

  test("hooks help names both places the log can be", () => {
    for (const spec of ["ardia hooks", "ardia hooks run"]) {
      const help = helpFor(spec, { linux: false, windows: true, columns: 200 });
      expect(help).toContain("%ARDIA_CLI_HOME%\\Logs\\hooks.log");
      expect(help).toContain("%LOCALAPPDATA%\\Ardia\\CLI\\Logs\\hooks.log");
    }
  });

  windows("a drive-relative path keeps a namespaced working folder", () => {
    expect(pyResolve("C:output.har", "\\\\?\\C:\\workspace\\project")).toBe("\\\\?\\C:\\workspace\\project\\output.har");
    expect(pyResolve("c:output.har", "C:\\workspace\\project")).toBe("C:\\workspace\\project\\output.har");
  });

  windows("names NTFS keeps apart get their own daemon, and case variants share one", () => {
    const root = scratch("fold");
    const dotted = join(root, "\u0130");
    const combined = join(root, "i\u0307");
    mkdirSync(dotted);
    mkdirSync(combined);
    const endpoint = { ws: undefined, port: undefined, dataDir: undefined };
    expect(endpointKey(endpoint, dotted, {})).not.toBe(endpointKey(endpoint, combined, {}));
    expect(browsePipeName(dotted, "s")).not.toBe(browsePipeName(combined, "s"));
    expect(windowsFold("C:\\\u00e9\u0436\u{1f600}a")).toBe("C:\\\u00c9\u0416\u{1f600}A");
    expect(browsePipeName(join(root, "Missing"), "s")).toBe(browsePipeName(join(root, "MISSING"), "s"));
  });

  windows("the grant's retry reports what the pipes say last and never repeats a request already sent", async () => {
    const root = scratch("grant");
    const file = controlFilePath(root, false, true);
    mkdirSync(join(root, "Chromium"));
    writeFileSync(file, JSON.stringify({ pid: process.pid, browser: "/devtools/browser/test", port: 9222, generation: 1 }));
    let asked = 0;
    const turned = await fromControl(file, null, async () => {
      asked += 1;
      if (asked === 1) throw new SocketFull();
      throw new NotConnected("access denied");
    }, undefined, root).catch((error: unknown) => error);
    expect(asked).toBe(2);
    expect(turned).not.toBeInstanceOf(ControlMissing);
    writeFileSync(join(root, "ardia.pipes"), `${"f".repeat(32)}\n`);
    asked = 0;
    const stale = await fromControl(file, null, async () => {
      asked += 1;
      if (asked === 1) throw new NotConnected("gone", true);
      if (asked === 2) throw new SocketFull();
      throw new NotConnected(asked === 3 ? "access denied" : "gone", asked !== 3);
    }, undefined, root).catch((error: unknown) => error);
    expect(asked).toBe(4);
    expect(stale).not.toBeInstanceOf(ControlMissing);
    asked = 0;
    await expect(fromControl(file, null, async () => {
      asked += 1;
      throw new SocketFull(true);
    }, undefined, root)).rejects.toThrow(SOCKET_FULL);
    expect(asked).toBe(1);
  });

  function share(path: string, rights: string): void {
    expect(spawnSync("icacls.exe", [path, "/grant", `*S-1-1-0:${rights}`], { windowsHide: true, timeout: 5000 }).status).toBe(0);
  }

  windows("history is copied only into a folder no one else can open", () => {
    const root = scratch("history");
    const work = join(root, "ardia-history-shared");
    mkdirSync(work);
    const env = { ...process.env, TMPDIR: root, TEMP: root, TMP: root };
    const input = JSON.stringify({ folder: join(root, "Default"), work, cutoff: 0, budget_ms: 5000 });
    const read = () => spawnSync(BUN, [join(SOURCE, "main.ts"), HISTORY_ARGUMENT], { input, env, windowsHide: true, timeout: 30_000 }).status;
    expect(read()).toBe(0);
    share(work, "(OI)(CI)R");
    expect(read()).toBe(2);
  }, 60_000);

  windows("a screenshot others could have replaced isn't shown", async () => {
    const root = scratch("shots");
    const file = join(root, "shot.png");
    writeFileSync(file, encodePng(new Image(4, 4, new Uint8Array(64).fill(200))));
    const info = statSync(file, { bigint: true });
    const shot = { path: file, dev: String(info.dev), ino: String(info.ino), size: Number(info.size) } as unknown as DisplayRef;
    expect(await readDisplayImage(shot, [root])).toMatchObject({ width: 4 });
    share(root, "R");
    expect(await readDisplayImage(shot, [root])).toMatchObject({ width: 4 });
    share(file, "W");
    expect(await readDisplayImage(shot, [root])).toBeNull();
    const folder = scratch("shots-folder");
    const other = join(folder, "shot.png");
    writeFileSync(other, encodePng(new Image(4, 4, new Uint8Array(64).fill(200))));
    const held = statSync(other, { bigint: true });
    share(folder, "W");
    expect(await readDisplayImage({ ...shot, path: other, dev: String(held.dev), ino: String(held.ino), size: Number(held.size) }, [folder])).toBeNull();
  }, 30_000);

  class BrokenPipe extends Duplex {
    override _read(): void {}
    override _write(_chunk: Buffer, _encoding: BufferEncoding, done: (error?: Error | null) => void): void {
      done(Object.assign(new Error("the pipe closed"), { code: "EPIPE" }));
    }
  }

  test("a pipe that closes on hello counts as full, and one that closes later doesn't", async () => {
    const greeting = new StreamConnection(new BrokenPipe() as unknown as PipeSocket);
    await expect(greeting.call("hello")).rejects.toThrow(SOCKET_FULL);
    const greeted = new StreamConnection(new BrokenPipe() as unknown as PipeSocket);
    greeted.greeted();
    const failed = await greeted.call("tabs").catch((error: unknown) => error as Error);
    expect((failed as Error).message).not.toContain(SOCKET_FULL);
    expect(failed).toMatchObject({ sent: true });
  });
});

describe("the shutdown watchdog", () => {
  const child = (body: string) =>
    spawnSync(BUN, ["-e", `const { armWatchdog, disarmWatchdog, loadLibc } = await import(${JSON.stringify(join(SOURCE, "libc.ts"))}); loadLibc(${JSON.stringify(process.env["ARDIA_LIBC_FILE"] ?? "")} || undefined); ${body}`], { encoding: "utf8", windowsHide: true, timeout: 15_000 });

  windows("ends a process whose shutdown is stuck in synchronous work", () => {
    const began = performance.now();
    const ran = child("console.log(armWatchdog(0, '', 0n, 0n, 300, 7)); const until = Date.now() + 10000; while (Date.now() < until) {} process.exit(9);");
    expect([ran.status, ran.stdout.trim()]).toEqual([7, "0"]);
    expect(performance.now() - began).toBeLessThan(8000);
  }, 20_000);

  windows("leaves a finished shutdown alone and can be armed again", () => {
    const ran = child("console.log(armWatchdog(0, '', 0n, 0n, 300, 7), armWatchdog(0, '', 0n, 0n, 300, 7) < 0, disarmWatchdog(), disarmWatchdog()); Bun.sleepSync(700); console.log(armWatchdog(0, '', 0n, 0n, 60000, 7), disarmWatchdog()); process.exit(0);");
    expect([ran.status, ran.stdout.trim().split(/\r?\n/u)]).toEqual([0, ["0 true 0 0", "0 0"]]);
  }, 20_000);
});

