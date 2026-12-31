import { expect, spyOn, test } from "bun:test";
import "./libc-loaded.ts";
import * as childProcess from "node:child_process";
import { randomUUID } from "node:crypto";
import { once } from "node:events";
import fs, { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, realpathSync, renameSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { constants as osConstants, tmpdir } from "node:os";
import { dirname, join, sep } from "node:path";
import { createInterface } from "node:readline";
import { Found } from "../src/browse/args.ts";
import { saveText } from "../src/browse/commands/batch.ts";
import { Ctx, pyResolve } from "../src/browse/commands/ctx.ts";
import * as daemonStart from "../src/browse/daemon/spawn.ts";
import { BrowseError } from "../src/browse/errors.ts";
import { fixtureDir } from "../src/browse/flows/fixture.ts";
import { defaultPath } from "../src/browse/media/paths.ts";
import { encodePng, Image } from "../src/browse/media/png.ts";
import { Absent, Link, linkOnPipe } from "../src/browse/exchange.ts";
import { cutSlotResult } from "../src/browse/stdio-client.ts";
import { launcherOf, processRows } from "../src/browse/session.ts";
import { rememberShot, shotTaken, snapshotShot } from "../src/browse/script/script.ts";
import { ControlMissing, fromControl } from "../src/browse/endpoint.ts";
import { closeFd, openDir, recoverAsides } from "../src/scripts/store-fs.ts";
import { closePath, O_DIRECTORY, openPath } from "../src/libc.ts";
import { type AppTabState, connectFailure, ControlRefused, controlSocket, NotConnected } from "../src/browse/state/apptabs.ts";
import { ControlLink } from "../src/browse/state/controllink.ts";
import type { State } from "../src/browse/state/state.ts";
import { dataTarget } from "../src/control.ts";
import { history } from "../src/browsing.ts";
import { ControlFailure, dataRoot, socketFile, withSession } from "../src/control.ts";
import { HISTORY_ARGUMENT } from "../src/flush-argument.ts";
import { PersistentDaemonConn, SessionDaemon, socketLink } from "../src/mcp/index.ts";
import { readDisplayImage, screenshotRoots } from "../src/mcp/server.ts";
import type { DisplayRef } from "../src/mcp/tools.ts";
import { errnoOf, expandUser, home, strerror, windowsName } from "../src/paths.ts";
import { copyTree } from "../src/plugins-cli.ts";
import { spawnGroup } from "../src/proc/group.ts";
import type { Build } from "../src/scripts/build.ts";
import { displayPath, relpath } from "../src/scripts/sourcemap.ts";
import { runList } from "../src/scripts/commands.ts";
import { Store } from "../src/scripts/store.ts";
import { newMeta } from "../src/scripts/userscript.ts";
import { SKILL_FILES } from "../src/skill-files.ts";
import { stale } from "../src/skill-gen.ts";
import * as skills from "../src/skills.ts";
import { controlFilePath } from "../src/socket-folder.ts";
import { extractMembers } from "../src/tar.ts";
import { logsRequest } from "../src/otlp.ts";
import { readConsent } from "../src/telemetry.ts";
import { mkdirs, nameOf, parentOf } from "../src/util/os-errors.ts";
import { PipeSocket, WindowsPipeServer } from "../src/windows-pipe.ts";
import { INVALID_HANDLE, ownerOnlyPipe, win32Api, WindowsJob } from "../src/windows.ts";

const windows = test.skipIf(process.platform !== "win32");

windows("packaged Windows history passes its remaining budget to the history child", () => {
  const root = mkdtempSync(join(tmpdir(), "ardia-history-child-"));
  const control = controlFilePath(root, false, true);
  const profile = join(dirname(control), "Default");
  const modulePath = process.argv[1];
  const calls: [string, readonly string[], childProcess.SpawnSyncOptions][] = [];
  const spawn = spyOn(childProcess, "spawnSync").mockImplementation((executable: string, args: readonly string[], options: childProcess.SpawnSyncOptions) => {
    calls.push([executable, args, options]);
    return { pid: 1, output: [], status: 0, signal: null, stdout: Buffer.from('{"rows":[]}'), stderr: Buffer.alloc(0) };
  });
  try {
    mkdirSync(profile, { recursive: true });
    writeFileSync(control, JSON.stringify({ pid: process.pid, browser: "/devtools/browser/test", port: 9222, generation: 1 }));
    writeFileSync(join(profile, "History"), "the parent must not open this invalid database");
    for (const path of ["B:/~BUN/root/ardia.exe", "/B:/~BUN/root/ardia.exe", "B:\\~BUN\\root\\ardia.exe"]) {
      process.argv[1] = path;
      expect(history(dataTarget(root), { days: 1, limit: undefined, profile: undefined, domains: false })).toEqual([]);
    }
    expect(calls).toHaveLength(3);
    for (const [executable, args, options] of calls) {
      const request = JSON.parse(String(options.input));
      expect(executable).toBe(process.execPath);
      expect(args).toEqual([HISTORY_ARGUMENT]);
      expect(request.folder).toBe(profile);
      expect(request.budget_ms).toBeGreaterThan(0);
      expect(request.budget_ms).toBeLessThanOrEqual(20_000);
      expect(options.timeout).toBe(request.budget_ms);
      expect(options.windowsHide).toBe(true);
    }
  } finally {
    spawn.mockRestore();
    if (modulePath === undefined) delete process.argv[1];
    else process.argv[1] = modulePath;
    rmSync(root, { recursive: true, force: true });
  }
});

function script(root: string, name: string, js: string): Build {
  const path = join(root, name + ".js");
  writeFileSync(path, js);
  const meta = newMeta(name);
  meta.matches = ["https://example.com/*"];
  return { path, meta, js, source: js, sourcemap: null, warnings: [] };
}

windows("Windows script store installs, adds, updates and removes with another script installed", async () => {
  const root = mkdtempSync(join(tmpdir(), "ardia-store-update-"));
  const store = new Store(root);
  try {
    expect(store.open(true)).toBe(true);
    await store.lock(() => false);
    expect(store.apply(script(root, "one", "first"))[1]).toBe(1n);
    expect(store.apply(script(root, "two", "second"))[1]).toBe(2n);
    expect(store.apply(script(root, "one", "updated"))[1]).toBe(3n);
    expect(store.apply(undefined, "two")[1]).toBe(4n);
    expect(store.installed().map((entry) => entry.get("id"))).toEqual(["one"]);
    expect(readFileSync(join(store.path, "scripts", "one", "script.js"), "utf8")).toBe("updated");
    const extension = join(store.path, "extension");
    expect(readdirSync(join(extension, "js"))).toEqual(["one.js"]);
    expect(readFileSync(join(extension, "js", "one.js"), "utf8")).toBe("updated");
    expect(store.generation()).toBe(4n);
    expect(store.extensionGeneration()).toBe(4n);
    expect(readdirSync(join(store.path, "scripts"))).toEqual(["one"]);
    expect(readdirSync(store.path).filter((name) => name.startsWith(".") && name !== ".lock")).toEqual([]);
  } finally {
    store.close();
    rmSync(root, { recursive: true, force: true });
  }
});

windows("Windows script store restores both old directories after a staged rename fails", async () => {
  const root = mkdtempSync(join(tmpdir(), "ardia-store-rollback-"));
  class FailingStore extends Store {
    failPublish = false;

    override publishExtension(staged: string | null): string | null {
      if (this.failPublish && staged !== null) rmSync(join(this.path, staged), { recursive: true });
      return super.publishExtension(staged);
    }
  }
  const store = new FailingStore(root);
  try {
    store.open(true);
    await store.lock(() => false);
    store.apply(script(root, "one", "old"));
    expect(() => store.commitRecord("missing-stage", "one", false)).toThrow("missing-stage");
    expect(readFileSync(join(store.path, "scripts", "one", "script.js"), "utf8")).toBe("old");
    store.failPublish = true;
    expect(() => store.apply(script(root, "one", "new"))).toThrow();
    expect(readFileSync(join(store.path, "scripts", "one", "script.js"), "utf8")).toBe("old");
    expect(readFileSync(join(store.path, "extension", "js", "one.js"), "utf8")).toBe("old");
    expect(store.generation()).toBe(1n);
    expect(store.extensionGeneration()).toBe(1n);
    expect(readdirSync(join(store.path, "scripts"))).toEqual(["one"]);
    expect(readdirSync(store.path).filter((name) => name.startsWith(".") && name !== ".lock")).toEqual([]);
  } finally {
    store.close();
    rmSync(root, { recursive: true, force: true });
  }
});

windows("Windows session discovery retains the launcher when a higher ancestor is absent or throws", () => {
  const launcher = { pid: process.ppid, ppid: process.ppid + 1, started: "123", name: "editor.exe" };
  const ancestor = { pid: launcher.ppid, ppid: 1, started: "100", name: "terminal.exe" };
  const complete = processRows((pid) => pid === launcher.pid ? launcher : ancestor);
  expect([...complete.values()]).toEqual([launcher, ancestor]);
  for (const fail of [() => null, () => { throw new Error("ancestor exited"); }]) {
    const partial = processRows((pid) => pid === launcher.pid ? launcher : fail());
    expect([...partial.values()]).toEqual([launcher]);
    expect(launcherOf(partial, launcher.pid)).toEqual(launcher);
  }
});

function running(pid: number): boolean {
  try {
    process.kill(pid, 0);
    return true;
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code === "ESRCH") return false;
    throw error;
  }
}

async function assertTreeStops(leaderExits: boolean, forgotten = false): Promise<void> {
  const code = `

    const child = Bun.spawn([process.execPath, "-e", "setInterval(() => {}, 1000)"], {
      stdio: ["ignore", "ignore", "ignore"],
      detached: true,
    });
    child.unref();
    console.log(child.pid);
    if (${leaderExits}) process.exit(0);
    setInterval(() => {}, 1000);
  `;
  const group = await spawnGroup([process.execPath, "-e", code], { stdout: "pipe" }, () => {});
  const lines = createInterface({ input: group.child.stdout! });
  let descendant: number | undefined;
  try {
    const ready = once(lines, "line");
    const [line] = await ready;
    descendant = Number(line);
    expect(Number.isSafeInteger(descendant) && descendant > 0).toBe(true);
    if (leaderExits) expect(await group.closed).toBe(0);
    else expect(running(group.pid)).toBe(true);
    expect(running(descendant)).toBe(true);
    expect(group.groupAlive()).toBe(true);
    if (forgotten) {
      group.forget();
      await Bun.sleep(500);
      expect(running(descendant)).toBe(true);
      return;
    }
    await group.terminate(1, 1);
    const deadline = performance.now() + 2000;
    while ((running(group.pid) || running(descendant)) && performance.now() < deadline) await Bun.sleep(10);
    expect(running(group.pid)).toBe(false);
    expect(running(descendant)).toBe(false);
  } finally {
    lines.close();
    await group.terminate();
    if (descendant !== undefined && Number.isSafeInteger(descendant) && descendant > 0 && running(descendant)) process.kill(descendant, "SIGKILL");
  }
}

windows("Windows Job Object terminates the helper and its live descendant", async () => {
  await assertTreeStops(false);
}, 10_000);

windows("Windows Job Object retains and terminates descendants after the leader exits", async () => {
  await assertTreeStops(true);
}, 10_000);

windows("a program a hook started keeps running after the hook ends by itself", async () => {
  await assertTreeStops(true, true);
}, 10_000);

async function assertJobStaysOpenAfter(finish: () => Promise<void>): Promise<void> {
  const shut = WindowsJob.prototype.close;
  let closes = 0;
  const outlive = spyOn(WindowsJob.prototype, "outlive").mockImplementation(() => false);
  const close = spyOn(WindowsJob.prototype, "close").mockImplementation(function (this: WindowsJob) {
    closes += 1;
    shut.call(this);
  });
  try {
    await finish();
    expect(closes).toBe(0);
    let hooks = 0;
    const deadline = performance.now() + 4000;
    do {
      hooks += 1;
      await finishEmptyHook();
    } while (closes <= hooks && performance.now() < deadline);
    expect(closes).toBe(hooks + 1);
  } finally {
    outlive.mockRestore();
    close.mockRestore();
  }
}

async function finishEmptyHook(): Promise<void> {
  const hook = await spawnGroup([process.execPath, "-e", ""], {}, () => {});
  await hook.closed;
  hook.forget();
}

windows("a job whose limit Windows won't lift stays open until its last program ends", async () => {
  await assertJobStaysOpenAfter(() => assertTreeStops(true, true));
}, 10_000);

windows("a job Windows can't count stays open until it can", async () => {
  await assertJobStaysOpenAfter(async () => {
    const count = spyOn(win32Api(), "QueryInformationJobObject").mockImplementation(() => false);
    try {
      await finishEmptyHook();
    } finally {
      count.mockRestore();
    }
  });
}, 10_000);

windows("Windows refuses to start the helper when job assignment is denied", async () => {
  const assign = spyOn(WindowsJob.prototype, "assign").mockImplementation(() => false);
  try {
    await expect(finishEmptyHook()).rejects.toThrow("track");
  } finally {
    assign.mockRestore();
  }
}, 10_000);

windows("named-pipe frames remain queued until the overlapped write completes, then drain exactly once", async () => {
  const pipe = "\\\\.\\pipe\\ardia-browse-flush-" + randomUUID();
  const { promise, resolve, reject } = Promise.withResolvers<PipeSocket>();
  const server = new WindowsPipeServer(pipe, resolve, reject);
  const link = await linkOnPipe(pipe, performance.now() + 1000);
  const peer = await promise;
  try {
    const body = Buffer.alloc(1024 * 1024, 97);
    const tail = Buffer.from("second\n");
    const flushes: string[] = [];
    const { promise: flushed, resolve: finish } = Promise.withResolvers<void>();
    link.onDrained = () => {
      if (link.queuedBytes === 0) finish();
    };
    const first = link.sendFrame(body, () => flushes.push("first"));
    const second = link.sendFrame(tail, () => flushes.push("second"));
    link.drain();
    expect(first.state).toBe("flushing");
    expect(first.withdraw()).toBe(false);
    expect(second.state).toBe("never-started");
    expect(link.queuedBytes).toBe(body.length + tail.length);
    await Bun.sleep(30);
    expect(flushes).toEqual([]);
    const chunks: Buffer[] = [];
    let total = 0;
    const { promise: received, resolve: complete } = Promise.withResolvers<void>();
    peer.on("data", (chunk: Buffer) => {
      chunks.push(chunk);
      total += chunk.length;
      if (total >= body.length + tail.length) complete();
    });
    await Promise.all([flushed, received]);
    expect([first.state, second.state]).toEqual(["fully-sent", "fully-sent"]);
    expect(link.queuedBytes).toBe(0);
    expect(flushes).toEqual(["first", "second"]);
    expect(Buffer.concat(chunks).equals(Buffer.concat([body, tail]))).toBe(true);
  } finally {
    link.destroy();
    peer.destroy();
    server.close();
  }
});

windows("an absent explicit MCP pipe reports daemon_unreachable and names the pipe", async () => {
  const pipe = "\\\\.\\pipe\\ardia-mcp-missing-" + randomUUID();
  const daemon = new SessionDaemon(new Found(), pipe);
  try {
    const answer = await daemon.run({ argv: ["ping"], stdin: null, json: false, full: false, maxOutput: null });
    expect(answer.exit).toBe(1);
    expect(answer.code).toBe("daemon_unreachable");
    expect(answer.err).toContain(pipe);
    expect(answer.err).toContain("no daemon pipe is listening");
  } finally {
    daemon.close();
  }
});

test("relative browse paths resolve a symlink in absolute and relative cwd before walking its parent", () => {
  const made = mkdtempSync(join(tmpdir(), "ardia-cwd-symlink-"));
  const root = pyResolve(made);
  const previous = process.cwd();
  try {
    const base = join(root, "base");
    const target = join(root, "target");
    const inner = join(target, "inner");
    mkdirSync(base);
    mkdirSync(inner, { recursive: true });
    const link = join(base, "link");
    symlinkSync(inner, link, process.platform === "win32" ? "junction" : "dir");
    const cwd = link + sep + "..";
    expect(pyResolve("x", cwd)).toBe(join(target, "x"));
    if (process.platform === "win32") expect(pyResolve(root.slice(0, 2) + "x", cwd)).toBe(join(target, "x"));
    process.chdir(root);
    const relativeCwd = join("base", "link") + sep + "..";
    expect(pyResolve("x", relativeCwd)).toBe(join(target, "x"));
    if (process.platform === "win32") expect(pyResolve("x", root.slice(0, 2) + relativeCwd)).toBe(join(target, "x"));
  } finally {
    process.chdir(previous);
    rmSync(made, { recursive: true, force: true });
  }
});

windows("linkOnPipe retries busy pipes until an instance frees up instead of reporting Absent", async () => {
  const pipe = "\\\\.\\pipe\\ardia-browse-busy-retry-" + randomUUID();
  const firstHandle = ownerOnlyPipe(pipe, true);
  expect(firstHandle).not.toBe(INVALID_HANDLE);
  const firstServer = new PipeSocket(firstHandle);
  const firstAccept = firstServer.accept();
  const firstClient = new PipeSocket(pipe);
  let secondServer: PipeSocket | undefined;
  let secondLink: Awaited<ReturnType<typeof linkOnPipe>> | undefined;
  try {
    await Promise.all([firstAccept, once(firstClient, "connect")]);
    const retry = linkOnPipe(pipe, performance.now() + 1500);
    await Bun.sleep(40);
    const secondHandle = ownerOnlyPipe(pipe, false);
    expect(secondHandle).not.toBe(INVALID_HANDLE);
    secondServer = new PipeSocket(secondHandle);
    const secondAccept = secondServer.accept();
    [secondLink] = await Promise.all([retry, secondAccept]);
    expect(secondLink.socket).toBeDefined();
  } finally {
    secondLink?.destroy();
    secondServer?.destroy();
    firstClient.destroy();
    firstServer.destroy();
  }
});

windows("linkOnPipe surfaces daemon_unreachable instead of Absent when a live pipe stays busy past deadline", async () => {
  const pipe = "\\\\.\\pipe\\ardia-browse-busy-timeout-" + randomUUID();
  const handle = ownerOnlyPipe(pipe, true);
  expect(handle).not.toBe(INVALID_HANDLE);
  const server = new PipeSocket(handle);
  const accept = server.accept();
  const client = new PipeSocket(pipe);
  try {
    await Promise.all([accept, once(client, "connect")]);
    let caught: unknown;
    try {
      await linkOnPipe(pipe, performance.now() + 80);
    } catch (error) {
      caught = error;
    }
    expect(caught).toBeInstanceOf(BrowseError);
    expect(caught).not.toBeInstanceOf(Absent);
    expect((caught as BrowseError).fallback).toBe("daemon_unreachable");
  } finally {
    client.destroy();
    server.destroy();
  }
});

test("PersistentDaemonConn closes the link when aborting or timing out a flushing frame", async () => {
  for (const mode of ["abort", "timeout"] as const) {
    const link = new Link();
    let terminated = 0;
    const writes: Uint8Array[] = [];
    link.socket = {
      write: (bytes) => {
        writes.push(bytes);
        return null;
      },
      pause: () => {},
      resume: () => {},
      ref: () => {},
      unref: () => {},
      terminate: () => {
        terminated += 1;
      },
    };
    const conn = new PersistentDaemonConn(link, () => {}, () => {}, () => {});
    const line = Buffer.from('{"argv":["click","#buy"]}\n', "utf8");
    const controller = new AbortController();
    const request = conn.request(line, 1, "click", mode === "timeout" ? 0.02 : 5, false, controller.signal);
    expect(link.queuedBytes).toBe(line.length);
    if (mode === "abort") controller.abort();
    await expect(request).rejects.toThrow();
    expect(terminated).toBe(1);
    expect(writes).toHaveLength(1);
    expect(link.queuedBytes).toBe(0);
  }
});

windows("linkOnPipe stops immediately when EBUSY backoff consumes the deadline", async () => {
  const pipe = "\\\\.\\pipe\\ardia-browse-busy-deadline-" + randomUUID();
  const handle = ownerOnlyPipe(pipe, true);
  expect(handle).not.toBe(INVALID_HANDLE);
  const server = new PipeSocket(handle);
  const accept = server.accept();
  const client = new PipeSocket(pipe);
  const nowSpy = spyOn(performance, "now");
  let ticks = 0;
  nowSpy.mockImplementation(() => {
    ticks += 1;
    return ticks <= 2 ? 0 : 100;
  });
  try {
    await Promise.all([accept, once(client, "connect")]);
    let caught: unknown;
    try {
      await linkOnPipe(pipe, 50);
    } catch (error) {
      caught = error;
    }
    expect(caught).toBeInstanceOf(BrowseError);
    expect(caught).not.toBeInstanceOf(Absent);
    expect((caught as BrowseError).fallback).toBe("daemon_unreachable");
  } finally {
    nowSpy.mockRestore();
    client.destroy();
    server.destroy();
  }
});

windows("Windows errnoOf, strerror, and mkdirs map libuv codes to POSIX constants", () => {
  const error = Object.assign(new Error("ENOENT: no such file"), { code: "ENOENT", errno: -4058 });
  expect(errnoOf(error)).toBe(osConstants.errno.ENOENT);
  expect(strerror(osConstants.errno.ENOENT)).toBe("no such file or directory");
  expect(strerror(4058)).toBe("no such file or directory");
  expect(parentOf("C:\\alpha\\beta\\file.txt")).toBe("C:\\alpha\\beta");
  expect(nameOf("C:\\alpha\\beta\\file.txt")).toBe("file.txt");
  const root = mkdtempSync(join(tmpdir(), "ardia-mkdirs-win-"));
  try {
    const nested = join(root, "a", "b", "c");
    mkdirs(nested, true, true);
    expect(readdirSync(join(root, "a", "b"))).toEqual(["c"]);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

windows("Windows path helpers handle backslashes, case-insensitive shot keys, and USERPROFILE", () => {
  expect(relpath("C:\\repo\\src\\index.ts", "C:\\repo")).toBe("src\\index.ts");
  expect(displayPath("C:\\repo", "C:\\repo\\src\\index.ts")).toBe("C:\\repo\\src\\index.ts");
  expect(displayPath(process.cwd(), join(process.cwd(), "src", "index.ts"))).toBe("src\\index.ts");
  const state = {} as State;
  const saved = rememberShot(state, "C:\\Temp\\Shot.PNG", { path: "C:\\Temp\\Shot.PNG" });
  expect(saved).not.toBeNull();
  expect(shotTaken(state, "c:/temp/shot.png")).toBe(saved);
  const previousHome = process.env["HOME"];
  const previousProfile = process.env["USERPROFILE"];
  delete process.env["HOME"];
  process.env["USERPROFILE"] = "C:\\Users\\Tester";
  try {
    const sock = controlSocket({
      endpoint: { source: "--port 9222", explicit: true } as never,
      caller: null,
      dataDir: "~\\ArdiaData",
      targetInfos: new Map(),
      appTabs: new Map(),
      appGenerations: new Map(),
    });
    expect(sock).toContain("\\\\.\\pipe\\ardia-control-");
  } finally {
    if (previousHome === undefined) delete process.env["HOME"];
    else process.env["HOME"] = previousHome;
    if (previousProfile === undefined) delete process.env["USERPROFILE"];
    else process.env["USERPROFILE"] = previousProfile;
  }
  const dest = mkdtempSync(join(tmpdir(), "ardia-tar-win-"));
  try {
    extractMembers(dest, [
      { name: "dir/file.txt", type: "0", mode: 0o644, mtime: 1_700_000_000, size: 2, data: Buffer.from("ok"), linkname: "" },
    ]);
    expect(readFileSync(join(dest, "dir", "file.txt"), "utf8")).toBe("ok");
  } finally {
    rmSync(dest, { recursive: true, force: true });
  }
});

test("skill-gen ignores CRLF line endings when checking staleness", () => {
  const folder = mkdtempSync(join(tmpdir(), "ardia-skill-crlf-"));
  try {
    for (const [name, text] of SKILL_FILES) {
      const target = join(folder, name);
      mkdirSync(dirname(target), { recursive: true });
      writeFileSync(target, text.replace(/\r?\n/g, "\r\n"), "utf8");
    }
    expect(stale(folder)).toEqual([]);
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
});

windows("skills.install skips fetching cua-driver on Windows", async () => {
  const root = mkdtempSync(join(tmpdir(), "ardia-skills-win-"));
  const previousCwd = process.cwd();
  const previousCliHome = process.env["ARDIA_CLI_HOME"];
  const fetchSpy = spyOn(globalThis, "fetch").mockImplementation(() => Promise.reject(new Error("fetch must not be called on Windows")));
  process.env["ARDIA_CLI_HOME"] = join(root, "cli-home");
  process.chdir(root);
  try {
    const result = await skills.install(["general"], true, true);
    expect(result.status).toBe(0);
    expect(fetchSpy).not.toHaveBeenCalled();
    expect(result.out.some((line) => line.includes("cua-driver"))).toBe(false);
    expect(readdirSync(join(root, ".agents", "skills"))).toEqual(["ardia"]);
  } finally {
    fetchSpy.mockRestore();
    process.chdir(previousCwd);
    if (previousCliHome === undefined) delete process.env["ARDIA_CLI_HOME"];
    else process.env["ARDIA_CLI_HOME"] = previousCliHome;
    rmSync(root, { recursive: true, force: true });
  }
});

test("windowsName names the last real component", () => {
  expect(windowsName("C:\\alpha\\beta\\.")).toBe("beta");
  expect(windowsName("a/b/./")).toBe("b");
  expect(windowsName("a\\b\\.\\.")).toBe("b");
  expect(windowsName("C:\\alpha\\.config")).toBe(".config");
  expect(windowsName("C:\\")).toBe("");
});

test("the history child accepts a work folder under an unnormalized temp root", () => {
  const root = mkdtempSync(join(tmpdir(), "ardia-history-temp-"));
  try {
    const temp = process.platform === "win32" ? root.replaceAll("\\", "/") : root + "//";
    const work = mkdtempSync(join(root, "ardia-history-"));
    const input = JSON.stringify({ folder: join(root, "Default"), work, cutoff: 0, budget_ms: 5000 });
    const child = childProcess.spawnSync(process.execPath, [join(import.meta.dir, "..", "src", "main.ts"), HISTORY_ARGUMENT], { input, env: { ...process.env, TMPDIR: temp, TEMP: temp, TMP: temp }, timeout: 60_000 });
    expect(child.status).toBe(0);
    expect(JSON.parse(child.stdout.toString()).kind).toBe("data");
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

windows("withSession keeps trying a control pipe that isn't there while Ardia starts", async () => {
  const root = mkdtempSync(join(tmpdir(), "ardia-starting-"));
  const pipe = socketFile(root);
  let now = 0;
  let server: PipeSocket | undefined;
  let seenAtServer = false;
  try {
    const watch = {
      seen: () => ({ running: true as const, uptime: 1 }),
      now: () => now,
      sleep: async (ms: number) => {
        now += ms;
        if (server !== undefined) return;
        server = new PipeSocket(ownerOnlyPipe(pipe, true));
        void server.accept().then(() => { seenAtServer = true; server?.destroy(); }, () => {});
      },
    };
    await expect(withSession(root, async () => {}, undefined, watch)).rejects.toBeInstanceOf(ControlFailure);
    expect(server).toBeDefined();
    expect(seenAtServer).toBe(true);
  } finally {
    server?.destroy();
    rmSync(root, { recursive: true, force: true });
  }
});

windows("socketLink stops waiting for a busy pipe when the call is cancelled", async () => {
  const pipe = "\\\\.\\pipe\\ardia-browse-busy-cancel-" + randomUUID();
  const server = new PipeSocket(ownerOnlyPipe(pipe, true));
  const accept = server.accept();
  const client = new PipeSocket(pipe);
  try {
    await Promise.all([accept, once(client, "connect")]);
    const cancel = new AbortController();
    const started = performance.now();
    setTimeout(() => cancel.abort(), 100);
    const caught = await socketLink(pipe, undefined, cancel.signal).catch((error: unknown) => error);
    expect(caught).toBeInstanceOf(BrowseError);
    expect((caught as BrowseError).code).toBe("interrupted");
    expect(performance.now() - started).toBeLessThan(5000);
  } finally {
    client.destroy();
    server.destroy();
  }
});

windows("a control link notices when Ardia closes its pipe", async () => {
  const pipe = "\\\\.\\pipe\\ardia-control-close-" + randomUUID();
  let asked = 0;
  const server = new WindowsPipeServer(pipe, (socket) => {
    socket.on("data", () => {
      asked += 1;
      if (asked === 1) socket.write('{"id":1,"result":{"app":"Ardia"}}\n');
      else socket.destroy();
    });
  }, (error) => { throw error; });
  try {
    const link = await ControlLink.open(pipe, null, process.pid);
    const closed = new Promise<void>((done) => link.onClose(done));
    const waiting = link.call("ping", null, 60).catch((error: unknown) => error);
    await closed;
    expect(link.closed).toBe(true);
    expect(await waiting).toBeInstanceOf(ControlRefused);
  } finally {
    server.close();
  }
});

windows("a removed skill stays removed when its recorded folder differs only in case", async () => {
  const root = mkdtempSync(join(tmpdir(), "ardia-skills-case-"));
  const previousHome = process.env["HOME"];
  const previousCliHome = process.env["ARDIA_CLI_HOME"];
  process.env["HOME"] = root;
  process.env["ARDIA_CLI_HOME"] = join(root, "cli-home");
  try {
    mkdirSync(join(root, ".claude"));
    mkdirSync(join(root, "cli-home"));
    const folder = join(root, ".claude", "skills", "ardia");
    writeFileSync(join(root, "cli-home", "skills.json"), JSON.stringify({ folders: [folder.toUpperCase()] }));
    const result = await skills.installDetected(false);
    expect(result.out.join("\n")).toContain("removed after an earlier install");
    expect(existsSync(folder)).toBe(false);
    await skills.refresh();
    expect(JSON.parse(readFileSync(join(root, "cli-home", "skills.json"), "utf8")).folders).toHaveLength(1);
  } finally {
    if (previousHome === undefined) delete process.env["HOME"];
    else process.env["HOME"] = previousHome;
    if (previousCliHome === undefined) delete process.env["ARDIA_CLI_HOME"];
    else process.env["ARDIA_CLI_HOME"] = previousCliHome;
    rmSync(root, { recursive: true, force: true });
  }
});

test("connectFailure marks only ENOENT as missing", () => {
  expect(connectFailure(Object.assign(new Error("gone"), { code: "ENOENT" })).missing).toBe(true);
  for (const code of ["EACCES", "EBUSY", "ECONNREFUSED"]) {
    expect(connectFailure(Object.assign(new Error(code), { code })).missing).toBe(false);
  }
});

windows("fromControl reports ControlMissing only when every Windows pipe candidate is missing", async () => {
  const root = mkdtempSync(join(tmpdir(), "ardia-endpoint-missing-"));
  const file = controlFilePath(root, false, true);
  try {
    mkdirSync(dirname(file), { recursive: true });
    writeFileSync(file, JSON.stringify({ pid: process.pid, browser: "/devtools/browser/test", port: 9222, generation: 1 }));
    writeFileSync(join(root, "ardia.pipes"), "f".repeat(32) + "\n");
    await expect(fromControl(file, null, async () => { throw new NotConnected("missing", true); }, undefined, root)).rejects.toBeInstanceOf(ControlMissing);
    let calls = 0;
    const mixed = await fromControl(file, null, async () => {
      calls += 1;
      throw new NotConnected(calls === 1 ? "missing" : "busy", calls === 1);
    }, undefined, root).catch((error: unknown) => error);
    expect(mixed).not.toBeInstanceOf(ControlMissing);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("recoverAsides restores replaced folders, removes leftovers and never brings back a removed one", () => {
  const root = mkdtempSync(join(tmpdir(), "ardia-store-recover-"));
  const scriptsDir = join(root, "Scripts");
  mkdirSync(join(scriptsDir, ".replaced.extension.0123456789ab"), { recursive: true });
  writeFileSync(join(scriptsDir, ".replaced.extension.0123456789ab", "generation"), "1\n");
  mkdirSync(join(scriptsDir, "one"));
  writeFileSync(join(scriptsDir, "one", "script.js"), "new");
  mkdirSync(join(scriptsDir, ".replaced.one.abcdef012345"));
  writeFileSync(join(scriptsDir, ".replaced.one.abcdef012345", "script.js"), "old");
  symlinkSync(join(scriptsDir, "one"), join(scriptsDir, ".replaced.two.111111111111"), "junction");
  for (const removed of [".old-three-old-222222222222", ".four-old-333333333333"]) mkdirSync(join(scriptsDir, removed));
  const parent = openPath(root, O_DIRECTORY);
  const dir = openDir(parent, "Scripts", false);
  try {
    recoverAsides(dir);
    expect(readFileSync(join(scriptsDir, "extension", "generation"), "utf8")).toBe("1\n");
    expect(readFileSync(join(scriptsDir, "one", "script.js"), "utf8")).toBe("new");
    expect(existsSync(join(scriptsDir, ".replaced.extension.0123456789ab"))).toBe(false);
    expect(existsSync(join(scriptsDir, ".replaced.one.abcdef012345"))).toBe(false);
    expect(existsSync(join(scriptsDir, "two"))).toBe(false);
    for (const name of ["old-three", "four"]) expect(existsSync(join(scriptsDir, name))).toBe(false);
  } finally {
    closeFd(dir);
    closePath(parent);
    rmSync(root, { recursive: true, force: true });
  }
});

test.skipIf(process.getuid?.() === 0)("a replaced folder that can't be deleted never comes back after its script is removed", () => {
  const root = mkdtempSync(join(tmpdir(), "ardia-store-stuck-"));
  const scriptsDir = join(root, "Scripts");
  const stuck = join(scriptsDir, ".replaced.one.abcdef012345");
  mkdirSync(join(scriptsDir, "one"), { recursive: true });
  mkdirSync(stuck);
  writeFileSync(join(stuck, "script.js"), "old");
  const refused = process.platform === "win32" ? spyOn(fs, "unlinkSync").mockImplementation(() => { throw Object.assign(new Error("in use"), { code: "EBUSY" }); }) : undefined;
  if (!refused) chmodSync(stuck, 0o500);
  const parent = openPath(root, O_DIRECTORY);
  const dir = openDir(parent, "Scripts", false);
  try {
    recoverAsides(dir);
    expect(readdirSync(scriptsDir).some((name) => name.startsWith(".old-one-"))).toBe(true);
    rmSync(join(scriptsDir, "one"), { recursive: true });
    recoverAsides(dir);
    expect(existsSync(join(scriptsDir, "one"))).toBe(false);
  } finally {
    closeFd(dir);
    closePath(parent);
    refused?.mockRestore();
    if (!refused) for (const name of readdirSync(scriptsDir)) chmodSync(join(scriptsDir, name), 0o700);
    rmSync(root, { recursive: true, force: true });
  }
});

async function listed(dataDir: string | undefined): Promise<{ code: number; said: string; complained: string }> {
  const said: string[] = [];
  const complained: string[] = [];
  const out = { say: (line: string) => said.push(line), complain: (line: string) => complained.push(line) } as unknown as Parameters<typeof runList>[1];
  const code = await runList({ sub: "list", dataDir, json: true } as unknown as Parameters<typeof runList>[0], out);
  return { code, said: said.join("\n"), complained: complained.join("\n") };
}

async function twoScripts(root: string): Promise<string> {
  const store = new Store(root);
  try {
    store.open(true);
    await store.lock(() => false);
    for (const name of ["one", "two"]) store.apply(script(root, name, name));
    return store.path;
  } finally {
    store.close();
  }
}

test("a data folder or plugin folder that is a link still opens", async () => {
  const made = mkdtempSync(join(tmpdir(), "ardia-linked-"));
  const link = join(made, "link");
  try {
    mkdirSync(join(made, "real"));
    symlinkSync(join(made, "real"), link, process.platform === "win32" ? "junction" : "dir");
    await twoScripts(link);
    expect(existsSync(join(made, "real", "Scripts", "scripts", "one"))).toBe(true);
    copyTree(link, join(made, "copy"));
    expect(existsSync(join(made, "copy", "Scripts", "scripts", "two"))).toBe(true);
  } finally {
    rmSync(made, { recursive: true, force: true });
  }
});

test("scripts list repairs and reads under one lock, so an uninstall that dies in between can't split them", async () => {
  const root = mkdtempSync(join(tmpdir(), "ardia-store-list-"));
  const unlock = Store.prototype.unlock;
  let damaged = false;
  try {
    const folder = await twoScripts(root);
    const spy = spyOn(Store.prototype, "unlock").mockImplementation(function (this: Store) {
      const held = this.lockFd !== null;
      unlock.call(this);
      if (!held || damaged) return;
      damaged = true;
      rmSync(join(folder, "scripts", "one"), { recursive: true });
      renameSync(join(folder, "extension"), join(folder, ".replaced.extension.0123456789ab"));
    });
    try {
      const first = await listed(root);
      expect(first.code).toBe(0);
      expect(JSON.parse(first.said).scripts).toHaveLength(2);
      expect(damaged).toBe(true);
    } finally {
      spy.mockRestore();
    }
    const second = JSON.parse((await listed(root)).said);
    expect(second.scripts).toHaveLength(1);
    expect(second.repaired).toContain("rebuilt");
    expect(JSON.parse(readFileSync(join(folder, "extension", "manifest.json"), "utf8")).content_scripts).toHaveLength(1);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("scripts list never shows half of a first installation", async () => {
  const root = mkdtempSync(join(tmpdir(), "ardia-store-first-"));
  const installed = Store.prototype.installed;
  let raced = false;
  let install = Promise.resolve("");
  const spy = spyOn(Store.prototype, "installed").mockImplementation(function (this: Store) {
    const found = installed.call(this);
    if (!raced) {
      raced = true;
      install = twoScripts(root);
    }
    return found;
  });
  try {
    mkdirSync(join(root, "Scripts"));
    const shown = JSON.parse((await listed(root)).said);
    expect(shown).toMatchObject({ scripts: [], generation: 0, repaired: null });
    await install;
    expect(JSON.parse((await listed(root)).said)).toMatchObject({ scripts: [{}, {}], generation: 2 });
  } finally {
    spy.mockRestore();
    rmSync(root, { recursive: true, force: true });
  }
});

async function withoutArdia(work: (root: string) => Promise<void>): Promise<void> {
  const home = mkdtempSync(join(tmpdir(), "ardia-store-offline-"));
  const names = ["ARDIA_DATA_DIR", "ARDIA_CONFIG_HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "HOME", "LOCALAPPDATA"];
  const previous = names.map((name) => process.env[name]);
  for (const name of names) delete process.env[name];
  process.env["HOME"] = process.env["LOCALAPPDATA"] = home;
  try {
    const root = dataRoot(undefined);
    expect(relpath(root, home)).not.toStartWith("..");
    mkdirSync(root, { recursive: true });
    await work(root);
  } finally {
    names.forEach((name, index) => {
      if (previous[index] === undefined) delete process.env[name];
      else process.env[name] = previous[index];
    });
    rmSync(home, { recursive: true, force: true });
  }
}

windows("scripts list without a running Ardia reports a change that stopped partway and writes nothing", () => withoutArdia(async (root) => {
  const records = join(await twoScripts(root), "scripts");
  expect(JSON.parse((await listed(undefined)).said).scripts).toHaveLength(2);
  renameSync(join(records, "one"), join(records, ".replaced.one.0123456789ab"));
  const before = readdirSync(records).sort();
  const result = await listed(undefined);
  expect(result.code).toBe(1);
  expect(result.complained).toContain("stopped partway");
  expect(readdirSync(records).sort()).toEqual(before);
}));

test("a folder in the lock file's place is refused and left empty", async () => {
  const root = mkdtempSync(join(tmpdir(), "ardia-store-lock-"));
  const store = new Store(root);
  try {
    mkdirSync(join(root, "Scripts", ".lock"), { recursive: true });
    store.open(false);
    await expect(store.lock(() => false)).rejects.toThrow();
    expect(readdirSync(join(root, "Scripts", ".lock"))).toEqual([]);
  } finally {
    store.close();
    rmSync(root, { recursive: true, force: true });
  }
});

windows("scripts list without a running Ardia waits for a change that is still being made", () => withoutArdia(async (root) => {
  const records = join(await twoScripts(root), "scripts");
  const writer = new Store(root);
  try {
    writer.open(false);
    await writer.lock(() => false);
    renameSync(join(records, "one"), join(records, ".replaced.one.0123456789ab"));
    const listing = listed(undefined);
    let settled = false;
    void listing.finally(() => { settled = true; });
    const deadline = performance.now() + 200;
    while (performance.now() < deadline) {
      await Bun.sleep(10);
      expect(settled).toBe(false);
    }
    renameSync(join(records, ".replaced.one.0123456789ab"), join(records, "one"));
    writer.unlock();
    const result = await listing;
    expect(result.code).toBe(0);
    expect(JSON.parse(result.said).scripts).toHaveLength(2);
  } finally {
    writer.close();
  }
}));

test("a cancelled MCP call leaves the daemon it was starting to come up", async () => {
  const root = mkdtempSync(join(tmpdir(), "ardia-mcp-start-"));
  const child = childProcess.spawn(process.execPath, ["-e", "setTimeout(() => {}, 60_000)"], { detached: true, stdio: "ignore" });
  const exited = () => child.exitCode !== null || child.signalCode !== null;
  const start = spyOn(daemonStart, "spawnDaemon").mockImplementation(() => ({ child, written: Promise.resolve(), exited }));
  const daemon = new SessionDaemon(new Found(), undefined);
  Object.assign(daemon, { root });
  let up = false;
  let tries = 0;
  const { promise: joined, resolve: destroy } = Promise.withResolvers<void>();
  spyOn(daemon as unknown as { openIfLive: () => Promise<Link | null> }, "openIfLive").mockImplementation(async () => {
    tries += 1;
    return up ? ({ destroy } as unknown as Link) : null;
  });
  try {
    const cancel = new AbortController();
    const call = (daemon as unknown as { persistentConn: (signal?: AbortSignal) => Promise<unknown> }).persistentConn(cancel.signal).catch((error: unknown) => error);
    const deadline = performance.now() + 5000;
    while (tries < 2 && performance.now() < deadline) await Bun.sleep(1);
    cancel.abort();
    expect(((await call) as BrowseError).code).toBe("interrupted");
    up = true;
    await Promise.race([joined, once(child, "exit")]);
    expect(start).toHaveBeenCalledTimes(1);
    expect(exited()).toBe(false);
  } finally {
    daemon.close();
    start.mockRestore();
    child.kill("SIGKILL");
    rmSync(root, { recursive: true, force: true });
  }
});

test("SessionDaemon aborts a shared persistent link only when closed or all waiters cancel", async () => {
  const seen: AbortSignal[] = [];
  const daemon = new SessionDaemon(new Found(), undefined);
  spyOn(daemon as unknown as { link: (signal?: AbortSignal) => Promise<Link> }, "link").mockImplementation((signal?: AbortSignal) => {
    if (signal) seen.push(signal);
    return new Promise<Link>((_, reject) => {
      signal?.addEventListener("abort", () => reject(new BrowseError("cancelled", 130, "interrupted")), { once: true });
    });
  });
  const open = (signal: AbortSignal) => (daemon as unknown as { persistentConn: (signal?: AbortSignal) => Promise<unknown> }).persistentConn(signal).catch((error: unknown) => error);
  try {
    const first = new AbortController();
    const second = new AbortController();
    const p1 = open(first.signal);
    const p2 = open(second.signal);
    expect(seen).toHaveLength(1);
    first.abort();
    expect(((await p1) as BrowseError).code).toBe("interrupted");
    expect(seen[0]?.aborted).toBe(false);
    second.abort();
    expect(((await p2) as BrowseError).code).toBe("interrupted");
    expect(seen[0]?.aborted).toBe(true);
    const p3 = open(new AbortController().signal);
    expect(seen).toHaveLength(2);
    daemon.close();
    expect(((await p3) as BrowseError).code).toBe("interrupted");
    expect(seen[1]?.aborted).toBe(true);
  } finally {
    daemon.close();
  }
});

windows("an older screenshot the daemon kept is still shown on Windows, and only that exact file", async () => {
  const root = mkdtempSync(join(tmpdir(), "ardia-kept-shot-"));
  try {
    const taken = join(root, "taken.png");
    writeFileSync(taken, encodePng(new Image(30, 20, new Uint8Array(30 * 20 * 4).fill(200))));
    const kept = snapshotShot({ path: taken, scale: null, dpr: null, viewport: null, image: null, region: null }, root) as DisplayRef;
    const roots = [realpathSync(root)];
    expect(await readDisplayImage(kept, roots)).toMatchObject({ mimeType: "image/png", width: 30, height: 20 });
    expect(await readDisplayImage({ ...kept, ino: "1" }, roots)).toBeNull();
    expect(await readDisplayImage({ ...kept, size: (kept.size as number) + 1 }, roots)).toBeNull();
    expect(await readDisplayImage(kept, [join(realpathSync(root), "elsewhere")])).toBeNull();
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

windows("the sharing choice Ardia saved is read on Windows", () => {
  const root = mkdtempSync(join(tmpdir(), "ardia-consent-"));
  try {
    for (const sharing of [true, false]) {
      writeFileSync(join(root, "telemetry.json"), JSON.stringify({ sharing, installId: "0f1e2d3c-4b5a-4978-8796-a5b4c3d2e1f0" }));
      expect(readConsent(root)?.get("sharing")).toBe(sharing);
    }
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("a kept screenshot in a folder under ~ is still shown", async () => {
  const root = mkdtempSync(join(tmpdir(), "ardia-home-shots-"));
  const previous = process.env["HOME"];
  const env = { AGENT_BROWSER_SCREENSHOT_DIR: `~${sep}shots` };
  process.env["HOME"] = root;
  try {
    const taken = defaultPath(new Ctx({} as State, {}, tmpdir(), env, null), "png");
    expect(existsSync(join(root, "shots"))).toBe(true);
    writeFileSync(taken, encodePng(new Image(30, 20, new Uint8Array(30 * 20 * 4).fill(200))));
    const kept = snapshotShot({ path: taken, scale: null, dpr: null, viewport: null, image: null, region: null }, dirname(taken)) as DisplayRef;
    expect(await readDisplayImage(kept, screenshotRoots(env, tmpdir()))).toMatchObject({ mimeType: "image/png", width: 30, height: 20 });
  } finally {
    if (previous === undefined) delete process.env["HOME"];
    else process.env["HOME"] = previous;
    rmSync(root, { recursive: true, force: true });
  }
});

windows("extra slashes after ~ keep the home folder", () => {
  for (const gap of ["\\", "/", "\\\\", "//", "/\\"]) expect(expandUser(`~${gap}shots`)).toBe(join(home(), "shots"));
  expect(expandUser("~//C:/shots")).toBe(`${join(home(), "C:")}\\shots`);
});

test("a cancelled change that was already on its way reports an unknown outcome", () => {
  expect(cutSlotResult("m", "click", "flushing")).toMatchObject({ id: "m", ok: false, exit: 1, code: "outcome_unknown" });
  for (const [command, state] of [["click", "partial"], ["get", "flushing"]] as const) {
    expect(cutSlotResult("m", command, state)).toMatchObject({ id: "m", ok: false, exit: 130, code: "interrupted" });
  }
});

test("shared usage names the system it came from", () => {
  const named: Partial<Record<NodeJS.Platform, [string, string]>> = { win32: ["Windows", "windows"], darwin: ["macOS", "darwin"], linux: ["Linux", "linux"] };
  const [os, osType] = named[process.platform] ?? [];
  const record = new Map<string, string>([["timestamp", "2026-12-23T00:00:00Z"], ["event", "cli_command"], ["uuid", randomUUID()], ["distinct_id", randomUUID()]]);
  const sent = JSON.parse(logsRequest("test", [record]).toString("utf8"));
  const values = (attributes: { key: string; value: { stringValue?: string } }[]) => Object.fromEntries(attributes.map((item) => [item.key, item.value.stringValue]));
  expect(values(sent.resourceLogs[0].resource.attributes)["os.type"]).toBe(osType);
  expect(values(sent.resourceLogs[0].scopeLogs[0].logRecords[0].attributes)["$os"]).toBe(os);
});

test.skipIf(process.platform === "win32")("macOS and Linux read a leading ~ as they did before Windows support", () => {
  const root = mkdtempSync(join(tmpdir(), "ardia-tilde-"));
  const previous = process.env["HOME"];
  const cwd = process.cwd();
  const socket = (dataDir: string) => controlSocket({ dataDir, endpoint: { source: "--port 9222", explicit: true } } as unknown as AppTabState);
  process.chdir(root);
  try {
    process.env["HOME"] = join(root, "home");
    expect(saveText("~/kept.txt", "kept")).toBe(join(root, "home", "kept.txt"));
    expect(saveText("~root/kept.txt", "kept")).toBe("~root/kept.txt");
    expect(socket("~/data")).toStartWith(join(root, "home", "data"));
    expect(socket("~root/data")).toStartWith("~root/data");
    delete process.env["HOME"];
    expect(fixtureDir("/work", "~/case")).toBe("/work/~/case");
  } finally {
    process.chdir(cwd);
    if (previous !== undefined) process.env["HOME"] = previous;
    rmSync(root, { recursive: true, force: true });
  }
});
