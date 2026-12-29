import { execFile, execFileSync, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { basename, dirname, join, resolve } from "node:path";
import { inspect } from "node:util";
import { forBuild, launchVariables, mergeLaunchEnv, scratchInstance, testCopyLaunch } from "./launchEnv.mjs";

import { isAlive } from "./pid.mjs";

export { isAlive, launchVariables, mergeLaunchEnv };

export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
function within(work, ms, late) {
  let timer;
  const expired = new Promise((settle) => { timer = setTimeout(settle, ms, late); });
  return Promise.race([work, expired]).finally(() => clearTimeout(timer));
}
const errorMessage = (error) => error instanceof Error ? error.message
  : typeof error === "string" ? error : inspect(error, { customInspect: false });

export async function withCleanup(run, cleanup) {
  let failed = false;
  let failure;
  try { return await run(); } catch (error) {
    failed = true;
    failure = error;
    throw error;
  } finally {
    try { await cleanup(); } catch (error) {
      if (!failed) throw error;
      throw new AggregateError([failure, error], `${errorMessage(failure)}\nCleanup failed: ${errorMessage(error)}`);
    }
  }
}

export const freePort = () => new Promise((resolve) => {
  const probe = createServer();
  probe.listen(0, "127.0.0.1", () => {
    const { port } = probe.address();
    probe.close(() => resolve(port));
  });
});
export function parsePort(value) {
  const n = Number(value);
  if (!/^\d+$/.test(String(value)) || n < 1 || n > 65535) throw new Error(`a port is an integer 1..65535, got ${value}`);
  return n;
}
export const pidList = (text) => [...new Set(text.split(/\s+/).filter(Boolean).map(Number))].filter((n) => Number.isInteger(n) && n > 0);
export const commandIsBinary = (command, binary) => command === binary || command.startsWith(`${binary} `);
export function listenerPids(port) {
  let r;
  for (let attempt = 0; attempt < 3; attempt++) {
    r = spawnSync("lsof", ["-nP", "-t", `-iTCP:${port}`, "-sTCP:LISTEN"], { encoding: "utf8", timeout: 20000 });
    if (!r.error && r.status <= 1) break;
  }
  if (r.error || r.status > 1) throw new Error(`lsof failed for port ${port}: ${r.error ?? r.stderr}`);
  return pidList(r.stdout);
}
export function parseProcessLine(line) {
  const m = /^\s*(\S+\s+\S+\s+\S+\s+\S+\s+\S+)\s+(.*\S)\s*$/.exec(line);
  return m ? { started: m[1], command: m[2] } : null;
}
export function processInfo(pid) {
  const r = spawnSync("ps", ["-ww", "-p", String(pid), "-o", "lstart=", "-o", "command="], { encoding: "utf8", timeout: 5000 });
  return r.status === 0 ? parseProcessLine(r.stdout) : null;
}
export function processTable(columns, tries = 3) {
  let r;
  for (let attempt = 0; attempt < tries; attempt++) {
    r = spawnSync("ps", ["-ww", "-ax", ...columns.flatMap((column) => ["-o", `${column}=`])], { encoding: "utf8", timeout: 20000, maxBuffer: 64 << 20 });
    if (r.status === 0) return r;
  }
  return r;
}
export function binaryPids(binary) {
  const r = processTable(["pid", "command"]);
  if (r.status !== 0) throw new Error(`ps failed: ${r.error?.code ?? r.signal ?? r.stderr}`);
  return new Set(r.stdout.split("\n").map((l) => /^\s*(\d+)\s+(.*)$/.exec(l))
    .filter((m) => m && commandIsBinary(m[2], binary)).map((m) => Number(m[1])));
}
export function ownedCandidate(listeners, before, commandOf, binary) {
  if (!listeners.length) return null;
  const commands = listeners.length === 1 ? [] : listeners.map((pid) => commandOf(pid));
  if (commands.some((command) => command == null)) return null;
  const candidates = listeners.length === 1 ? listeners : listeners.filter((_, i) => commandIsBinary(commands[i], binary));
  if (candidates.length !== 1) throw new Error(`port has ${listeners.length} listeners: ${listeners.join(", ")}`);
  const [pid] = candidates;
  const command = commandOf(pid);
  if (before.has(pid)) throw new Error(`port listener ${pid} predates the launch`);
  if (command == null) return null;
  if (!commandIsBinary(command, binary)) throw new Error(`port listener ${pid} is not ${binary}: ${command}`);
  return pid;
}
export function findLaunched(listeners, before, identify, binary) {
  const seen = new Map();
  const pid = ownedCandidate(listeners, before, (p) => { seen.set(p, identify(p)); return seen.get(p)?.command; }, binary);
  const info = pid && seen.get(pid);
  return { owned: info ? { pid, started: info.started } : null, unnamed: [...seen].find(([, known]) => !known)?.[0] ?? null };
}
export const realPath = (path) => { try { return realpathSync(path); } catch { return path; } };
function spawnedPids(binary, before, port, dataDirs) {
  const r = processTable(["pid", "ppid", "command"]);
  if (r.status !== 0) return [];
  const rows = r.stdout.split("\n").map((l) => /^\s*(\d+)\s+(\d+)\s+(.*)$/.exec(l)).filter(Boolean)
    .map((m) => ({ pid: Number(m[1]), ppid: Number(m[2]), command: m[3] }));
  let listening = [];
  try { listening = listenerPids(port); } catch {}
  return rows.filter((row) => commandIsBinary(row.command, binary) && !before.has(row.pid)).map((row) => row.pid)
    .filter((pid) => listening.includes(pid) ||
      rows.some((child) => child.ppid === pid && dataDirs.some((dir) => child.command.includes(`--user-data-dir=${dir}`))));
}
async function killSpawned(pids) {
  for (const pid of pids) try { process.kill(pid, "SIGTERM"); } catch {}
  for (const end = Date.now() + 5000; pids.some(isAlive) && Date.now() < end; await sleep(100));
  for (const pid of pids.filter(isAlive)) try { process.kill(pid, "SIGKILL"); } catch {}
}
export const binaryOf = (app) => join(app, "Contents/MacOS",
  execFileSync("plutil", ["-extract", "CFBundleExecutable", "raw", join(app, "Contents/Info.plist")]).toString().trim());
export const appEnv = (app, env) => {
  const binary = binaryOf(app);
  const forThisBuild = forBuild(binary, env);
  if (basename(binary) !== "Netnyahoo") return forThisBuild;
  const legacy = Object.fromEntries(Object.entries(forThisBuild).filter(([k]) => k.startsWith("ARDIA_")).map(([k, v]) => [`NETNYAHOO_${k.slice("ARDIA_".length)}`, v]));
  return { ...forThisBuild, ...legacy };
};
export const onScreenWindows = (pid) => JSON.parse(execFileSync("osascript", ["-l", "JavaScript", "-e",
  `ObjC.import("CoreGraphics"); JSON.stringify(ObjC.deepUnwrap(ObjC.castRefToObject($.CGWindowListCopyWindowInfo($.kCGWindowListOptionOnScreenOnly, 0)))
     .filter((w) => w.kCGWindowOwnerPID === ${pid} && w.kCGWindowLayer <= 0 && w.kCGWindowLayer > -2000000).map((w) => w.kCGWindowNumber))`], { timeout: 20000 }).toString());

const profileColors = ["plum", "blue", "green", "orange", "red"];
export function session({ profiles = ["Personal"], windows = [{}], tabs = [], ...rest } = {}) {
  const ps = profiles.map((p, i) => {
    const o = typeof p === "string" ? { name: p } : p;
    return { id: o.id ?? (i ? o.name.toLowerCase() : "default"), name: o.name ?? o.id, color: o.color ?? profileColors[i % 5], icon: null, createdAt: i, ...o };
  });
  const ws = windows.map((w, i) => ({ id: w.id ?? `w${i + 1}`, profileId: ps[0].id, ...w }));
  const ts = tabs.map((t) => {
    const windowId = t.windowId ?? ws[0].id;
    return { windowId, profileId: ws.find((w) => w.id === windowId)?.profileId ?? ps[0].id, url: "", title: "", favicon: null,
      pinned: false, muted: false, zoom: 1, customTitle: null, customIcon: null, pinnedUrl: null, openerId: null,
      createdAt: 1, lastActiveAt: 1, ...t };
  });
  const fullWindows = ws.map((w, i) => {
    const tabIds = w.tabIds ?? ts.filter((t) => t.windowId === w.id).map((t) => t.id);
    const activeTabIds = w.activeTabIds ?? Object.fromEntries(ps.map((p) => [p.id, ts.find((t) => t.windowId === w.id && t.profileId === p.id)?.id])
      .filter(([, id]) => id));
    return { incognito: false, sidebarOpen: true, frame: [80, 80, 1280, 800], createdAt: i + 1, ...w, tabIds, activeTabIds };
  });
  return {
    version: 2,
    profiles: Object.fromEntries(ps.map((p) => [p.id, p])),
    profileOrder: ps.map((p) => p.id),
    windows: fullWindows, windowOrder: fullWindows.map((w) => w.id), focusedWindowId: fullWindows[0]?.id ?? null, tabs: ts,
    groups: [], splits: [], closedTabs: [], closedWindows: [], closedGroups: [], cleanedTabs: [],
    ...rest,
  };
}

export async function devtools(target, { name = target.url, connectTimeout } = {}) {
  const ws = new WebSocket(target.webSocketDebuggerUrl);
  let timer;
  try {
    await new Promise((resolve, reject) => {
      ws.onopen = resolve;
      ws.onerror = () => reject(new Error(`DevTools connection to ${name} failed`));
      if (connectTimeout !== undefined) timer = setTimeout(() => {
        ws.close();
        reject(new Error(`DevTools connection to ${name} timed out`));
      }, connectTimeout);
    });
  } finally { clearTimeout(timer); }
  let seq = 0, closed = false;
  const pending = new Map(), listeners = new Map();
  ws.onmessage = (m) => {
    const msg = JSON.parse(m.data);
    if (msg.id && pending.has(msg.id)) {
      pending.get(msg.id)(msg);
      pending.delete(msg.id);
    } else if (msg.method) for (const fn of listeners.get(msg.method) ?? []) fn(msg.params);
  };
  ws.onclose = () => {
    closed = true;
    for (const [, r] of pending) r({ error: "the target closed before replying" });
    pending.clear();
  };
  const send = async (method, params = {}, { timeout = 10000 } = {}) => {
    if (closed) throw new Error(`DevTools: ${name} closed (${method})`);
    const id = ++seq;
    const reply = new Promise((r) => pending.set(id, r));
    ws.send(JSON.stringify({ id, method, params }));
    const msg = await within(reply, timeout, { error: "cdp timeout" });
    pending.delete(id);
    if (msg.error) throw new Error(`${method}: ${JSON.stringify(msg.error)}`);
    return msg.result;
  };
  return {
    target,
    send,
    async eval(expression, { userGesture = false, awaitPromise = true, timeout } = {}) {
      const r = await send("Runtime.evaluate", { expression, returnByValue: true, awaitPromise, userGesture }, { timeout });
      if (r.exceptionDetails) throw new Error(`page: ${r.exceptionDetails.exception?.description ?? r.exceptionDetails.text}`);
      return r.result?.value;
    },
    on(event, fn) {
      listeners.set(event, [...(listeners.get(event) ?? []), fn]);
      return () => listeners.set(event, (listeners.get(event) ?? []).filter((f) => f !== fn));
    },
    get closed() { return closed; },
    close() { try { ws.close(); } catch {} },
  };
}

export async function browserAt(port, { timeout = 120_000 } = {}) {
  const end = Date.now() + timeout;
  try {
    const { webSocketDebuggerUrl } = await fetch(`http://127.0.0.1:${port}/json/version`, { signal: AbortSignal.timeout(timeout) }).then((r) => r.json());
    return await devtools({ url: "browser", webSocketDebuggerUrl }, { connectTimeout: Math.max(1, end - Date.now()) });
  } catch (error) {
    throw error.name === "TimeoutError" ? new Error(`the browser gave no answer on DevTools port ${port} within ${timeout / 1000} s`) : error;
  }
}

class Instance {
  constructor(record) {
    Object.assign(this, record);
    this.evalQueue = Promise.resolve();
    this.evalSeq = 0;
  }
  get alive() { return isAlive(this.pid) && this.stillOwned(); }
  stillOwned() {
    const info = processInfo(this.pid);
    return !!info && info.started === this.started && commandIsBinary(info.command, this.binary);
  }
  get exited() { return !isAlive(this.pid); }
  save(meta) {
    if (meta) this.meta = { ...this.meta, ...meta };
    const { evalQueue, evalSeq, ...record } = this;
    writeFileSync(join(this.data, "instance.json"), JSON.stringify(record, null, 2));
    return this;
  }

  eval(body, { timeout = 20000 } = {}) {
    const run = this.evalQueue.then(() => this.#eval(body, timeout));
    this.evalQueue = run.catch(() => {});
    return run;
  }
  async #eval(body, timeout) {
    const id = `e${Date.now()}-${process.pid}-${++this.evalSeq}`;
    const result = join(this.data, "dev-eval-result.json");
    writeFileSync(join(this.data, "dev-eval.js"), `// ${id}\n${body}`);
    const deadline = Date.now() + timeout;
    for (let polls = 0; Date.now() < deadline; polls++) {
      if (polls % 4 === 0 && !isAlive(this.pid)) throw Object.assign(new Error(`the app (pid ${this.pid}) exited`), { appDied: true });
      try {
        const out = JSON.parse(readFileSync(result, "utf8"));
        if (out.id === id) {
          if (out.error) throw Object.assign(new Error(out.error), { fromApp: true });
          return out.result;
        }
      } catch (e) {
        if (e.fromApp) throw e;
        if (!(e instanceof SyntaxError) && e.code !== "ENOENT") throw e;
      }
      await sleep(25);
    }
    throw new Error(`eval timed out after ${timeout} ms: ${body.slice(0, 80)}`);
  }

  async targets() { return (await fetch(`http://127.0.0.1:${this.port}/json/list`)).json(); }
  async pageTarget(urlPart) {
    const test = typeof urlPart === "function" ? urlPart : (t) => t.url.includes(urlPart);
    return (await this.targets()).find((t) => t.type === "page" && test(t)) ?? null;
  }
  async page(urlPart, { timeout = 10000 } = {}) {
    const deadline = Date.now() + timeout;
    for (;;) {
      const t = await this.pageTarget(urlPart);
      if (t) return devtools(t);
      if (Date.now() > deadline) throw new Error(`no page for ${urlPart}`);
      if (!isAlive(this.pid)) throw new Error(`the app (pid ${this.pid}) exited`);
      await sleep(100);
    }
  }
  browser(options) { return browserAt(this.port, options); }
  windows() { return onScreenWindows(this.pid); }

  async quit({ timeout = 15000, graceful = true } = {}) {
    const gone = async (ms) => {
      for (const end = Date.now() + ms; Date.now() < end; await sleep(100)) if (!isAlive(this.pid)) return true;
      return !isAlive(this.pid);
    };
    if (!this.stillOwned()) return { how: "gone" };
    if (graceful) {
      spawnSync("osascript", ["-l", "JavaScript", "-e",
        `ObjC.import("AppKit"); const a = $.NSRunningApplication.runningApplicationWithProcessIdentifier(${this.pid}); a.isNil() ? "none" : a.terminate`], { timeout: 10000 });
      if (await gone(timeout)) return { how: "quit" };
    }
    if (!this.stillOwned()) return { how: "gone" };
    process.kill(this.pid, "SIGTERM");
    if (await gone(3000)) return { how: "SIGTERM" };
    if (this.stillOwned()) process.kill(this.pid, "SIGKILL");
    await gone(2000);
    return { how: "SIGKILL" };
  }
  kill(signal = "SIGKILL") { if (this.stillOwned()) process.kill(this.pid, signal); }
  output() { return existsSync(this.log) ? readFileSync(this.log, "utf8") : ""; }
}

export const UBO_ID = "blockjmkbacgjkknlgpkjjiijinjdanf";
export const LEGACY_UBO_ID = "fajbdaomknpkicfjcpipdmcpoamdmilh";
export const UBO_IDS = [UBO_ID, LEGACY_UBO_ID];

export function uboIdOf(app) {
  try {
    const manifest = JSON.parse(readFileSync(join(app, "Contents/Resources/Extensions/ublock/manifest.json"), "utf8"));
    if (typeof manifest.key === "string" && manifest.key) {
      const digest = createHash("sha256").update(Buffer.from(manifest.key, "base64")).digest();
      let id = "";
      for (let i = 0; i < 16; i += 1) {
        id += String.fromCharCode(97 + (digest[i] >> 4)) + String.fromCharCode(97 + (digest[i] & 0xf));
      }
      return id;
    }
  } catch {}
  return UBO_ID;
}

export async function uboReady(port, { seconds = 90, until = Date.now() + seconds * 1000, onStarted, onTiming } = {}) {
  const left = () => Math.max(1, until - Date.now());
  while (Date.now() < until) {
    const list = await fetch(`http://127.0.0.1:${port}/json/list`, { signal: AbortSignal.timeout(Math.min(5000, left())) })
      .then((r) => r.json(), () => []);
    const background = list.find((t) => t.type === "background_page" && UBO_IDS.some((id) => t.url.includes(id)));
    if (background) {
      const session = await devtools(background, { connectTimeout: left() }).catch(() => null);
      try {
        const started = session && (!onStarted || await session.eval("Boolean(self.µBlock?.isReadyPromise)", {
          timeout: Math.min(10_000, left()),
        }).catch(() => false));
        if (started) {
          onStarted?.();
          const answer = await session.eval(
            `self.µBlock?.isReadyPromise ? µBlock.isReadyPromise.then(() => ({
              ready: µBlock.supportStats.allReadyAfter ?? "ready", origin: self.vAPI?.T0, resolved: Date.now()
            })) : null`,
            { timeout: Math.min(onStarted ? 75_000 : 10_000, left()) },
          ).catch(() => null);
          if (answer?.ready) {
            onTiming?.({ origin: answer.origin, resolved: answer.resolved });
            return answer.ready;
          }
        }
      } finally {
        session?.close();
      }
    }
    await sleep(Math.min(500, left()));
  }
  throw new Error(`uBlock Origin wasn't ready within ${seconds} s`);
}

export async function launch(app, opts = {}) {
  if (opts.arch !== undefined && !["arm64", "x86_64"].includes(opts.arch)) throw new Error(`arch is arm64 or x86_64, got ${opts.arch}`);
  app = resolve(app);
  const installed = (path) => [path, realPath(path)].some((candidate) => /^\/(applications|system)(\/|$)/i.test(candidate));
  if (installed(app) || (opts.runsFrom && installed(resolve(opts.runsFrom))))
    throw new Error("never an installed app: pass a build (apps/browser/build-*)");
  app = realPath(app);
  const data = resolve(opts.data ?? join(process.env.TMPDIR ?? "/tmp", `ac-instance-${process.pid}-${Date.now()}`));
  if (opts.fresh) rmSync(data, { recursive: true, force: true });
  mkdirSync(data, { recursive: true });
  for (const f of ["dev-eval.js", "dev-eval-result.json", "instance.json"]) rmSync(join(data, f), { force: true });
  if (opts.session) writeFileSync(join(data, "session.json"), JSON.stringify(opts.session));
  if (opts.onboarded) writeFileSync(join(data, "onboarding.json"), JSON.stringify({ version: 1, completedAt: 1 }));
  if (opts.probe) writeFileSync(join(data, "perf-probe"), "");
  for (const [name, text] of Object.entries(opts.files ?? {})) writeFileSync(join(data, name), typeof text === "string" ? text : JSON.stringify(text));
  const runsFrom = opts.runsFrom ? realPath(resolve(opts.runsFrom)) : app;
  const binary = join(runsFrom, "Contents/MacOS", basename(binaryOf(app)));
  const port = opts.port ? parsePort(opts.port) : await freePort();
  const busy = listenerPids(port);
  if (busy.length) throw new Error(`DevTools port ${port} is already in use by pid ${busy.join(", ")}`);
  const switches = [opts.switches].flat().filter(Boolean).join(" ");
  const copy = testCopyLaunch({
    ARDIA_BACKGROUND: "1", ARDIA_DATA_DIR: data, ARDIA_REMOTE_DEBUGGING_PORT: String(port),
    ...launchVariables({
      instance: scratchInstance(data, { ...(switches ? { chromiumSwitches: switches } : {}), ...opts.instance }),
      test: opts.test, trace: opts.trace, switchOverrides: opts.switchOverrides,
    }),
  }, { env: opts.env, args: opts.args, cast: opts.cast });
  const env = appEnv(app, copy.env);
  const log = resolve(opts.log ?? join(data, "app.out.log"));
  const { args } = copy;
  const before = binaryPids(binary);
  const openArgs = ["-g", "-n", ...(opts.arch ? ["--arch", opts.arch] : []), ...Object.entries(env).filter(([, v]) => v !== null && v !== undefined).flatMap(([k, v]) => ["--env", `${k}=${v}`]),
    "--stdout", log, "--stderr", log, ...(opts.urls?.length ? ["-a", app, ...opts.urls] : [app]), ...(args.length ? ["--args", ...args] : [])];
  const launchedAt = Date.now();
  opts.beforeOpen?.(launchedAt);
  await new Promise((done, fail) => execFile("open", openArgs, { timeout: 30000 }, (error) => (error ? fail(error) : done())));
  let owned = null, unnamed = null;
  try {
    for (const end = Date.now() + (opts.startTimeout ?? 60000); !owned && Date.now() < end; await sleep(100)) {
      opts.track?.();
      ({ owned, unnamed } = findLaunched(listenerPids(port), before, processInfo, binary));
    }
    if (!owned && unnamed) throw new Error(`pid ${unnamed} listens on DevTools port ${port}, but ps didn't say within ${(opts.startTimeout ?? 60000) / 1000} s whether it is the app (log: ${log})`);
    if (!owned) throw new Error(`the app didn't listen on DevTools port ${port} within ${(opts.startTimeout ?? 60000) / 1000} s (log: ${log})`);
    opts.track?.();
  } catch (e) {
    if (opts.teardown) return withCleanup(() => { throw e; }, () => opts.teardown());
    const dirs = [...new Set([data, realPath(data)])];
    let spawned = [];
    for (const end = Date.now() + 10000; !spawned.length && Date.now() < end; await sleep(250)) spawned = spawnedPids(binary, before, port, dirs);
    await killSpawned(spawned);
    throw e;
  }
  return new Instance({ app: runsFrom, binary, data, port, log, launchedAt, ...owned, meta: opts.meta ?? {} }).save();
}

export function attach(dir) {
  dir = resolve(dir);
  const file = [join(dir, "instance.json"), join(dir, "data", "instance.json")].find(existsSync);
  if (!file) throw new Error(`no instance recorded in ${dir}`);
  const instance = new Instance(JSON.parse(readFileSync(file, "utf8")));
  if (!instance.stillOwned()) throw Object.assign(new Error(`the instance in ${dirname(file)} (pid ${instance.pid}) has gone`), { gone: true, instance });
  return instance;
}
