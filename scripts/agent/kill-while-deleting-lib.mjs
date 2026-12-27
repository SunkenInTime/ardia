import { execFileSync, spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { closeSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, openSync, readFileSync, readdirSync, realpathSync, rmSync, statSync, writeFileSync } from "node:fs";
import net from "node:net";
import { basename, dirname, join, relative } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { Worker, parentPort } from "node:worker_threads";
import { waitForStart } from "../lib/control-start.mjs";

export const wait = (ms) => new Promise((done) => setTimeout(done, ms));
const breath = () => new Promise((done) => setImmediate(done));

export async function until(test, seconds, what, every = 50) {
  for (const end = Date.now() + seconds * 1000; Date.now() < end;) {
    const value = await test();
    if (value) return value;
    await (every ? wait(every) : breath());
  }
  throw new Error(`${what} didn't happen in ${seconds} s`);
}

const list = (folder) => { try { return readdirSync(folder); } catch { return []; } };

export function files(folder) {
  try {
    return readdirSync(folder, { recursive: true, withFileTypes: true })
      .filter((entry) => entry.isFile()).map((entry) => join(entry.parentPath, entry.name)).sort();
  } catch { return []; }
}

export const sums = (folder) => Object.fromEntries(files(folder)
  .map((file) => [relative(folder, file), createHash("sha256").update(readFileSync(file)).digest("hex")]));

export function changedFiles(before, now) {
  return [...new Set([...Object.keys(before), ...Object.keys(now)])].filter((file) => before[file] !== now[file]).sort();
}

function rows(file, scratch, sql) {
  const folder = mkdtempSync(join(scratch, "db-"));
  const copy = join(folder, "copy");
  for (const extra of ["", "-journal", "-wal"]) if (existsSync(file + extra)) copyFileSync(file + extra, copy + extra);
  const database = new DatabaseSync(copy);
  try { return database.prepare(sql).all(); } finally {
    database.close();
    rmSync(folder, { recursive: true, force: true });
  }
}
const readAll = (folder, name, scratch, sql) => files(folder).filter((file) => basename(file) === name).flatMap((file) => rows(file, scratch, sql));
export const cookies = (folder, scratch) => readAll(folder, "Cookies", scratch, "select name from cookies").map((row) => row.name).sort();
export const visits = (folder, scratch) => readAll(folder, "History", scratch, "select url from urls").map((row) => row.url).sort();
export const cookieFolder = (folder, name, scratch) => {
  const file = files(folder).filter((one) => basename(one) === "Cookies").find((one) => rows(one, scratch, "select name from cookies").some((row) => row.name === name));
  return file && join(file, "..");
};

export function mentions(folder, words) {
  const wanted = words.flatMap((word) => [Buffer.from(word), Buffer.from(word, "utf16le")]);
  return files(folder).filter((file) => {
    const bytes = readFileSync(file);
    return wanted.some((word) => bytes.includes(word));
  }).map((file) => relative(folder, file));
}

export class Case {
  constructor(root) {
    this.root = root;
    this.data = join(root, "config", "ardia");
    this.engine = join(this.data, "Chromium");
    this.cache = join(root, "cache", "ardia", "Chromium");
    mkdirSync(this.data, { recursive: true });
  }
  session() { return JSON.parse(readFileSync(join(this.data, "session.json"), "utf8")); }
  staged() { return list(this.data).filter((name) => name.startsWith(".session.json.") && name.endsWith(".tmp")); }
  gone(folder) { return !existsSync(join(this.engine, folder)) && !existsSync(join(this.cache, folder)); }
}

export function processesOf(root) {
  const table = execFileSync("ps", ["-axww", "-o", "pid=,command="], { encoding: "utf8", maxBuffer: 64 * 1024 * 1024 });
  return table.split("\n").filter((line) => line.includes(`${root}/`)).map((line) => Number(line.trim().split(/\s+/)[0])).filter((pid) => pid !== process.pid);
}

export function binaryOf(app) {
  if (!app.endsWith(".app")) return app;
  const plist = join(app, "Contents", "Info.plist");
  return join(app, "Contents", "MacOS", execFileSync("plutil", ["-extract", "CFBundleExecutable", "raw", plist], { encoding: "utf8" }).trim());
}

export function whyNotSafe(app, platform = process.platform) {
  if (platform === "darwin") return null;
  const beside = dirname(realpathSync(app));
  const runtime = [beside, join(beside, "..", "lib", "ardia")].find((folder) => existsSync(join(folder, "libardia_app.so")) || existsSync(join(folder, "ardia-ui")));
  if (!runtime || !existsSync(join(runtime, "libardia_app.so"))) return `${app} has no libardia_app.so beside it, so it may be an old build that ignores the throwaway folder and opens the real profile`;
  return existsSync(join(runtime, "ardia-ui")) ? `${app} comes with ardia-ui, an old build that ignores the throwaway folder and opens the real profile` : null;
}

export const LONGEST_SOCKET_PATH = 100;
export const socketOf = (root) => join(root, "config", "ardia", "ArdiaControl.sock");

export function launchEnv(home, inherited = process.env, platform = process.platform) {
  const clean = Object.fromEntries(Object.entries(inherited).filter(([name]) => !name.startsWith("ARDIA_") && !name.startsWith("CHROME_")));
  return {
    ...clean, ARDIA_DATA_DIR: home.data, ARDIA_BACKGROUND: "1", ARDIA_TEST: "keychain=file,appDialog", RUST_LOG: "info",
    ...(platform === "darwin" ? {} : { HOME: home.root, XDG_CONFIG_HOME: join(home.root, "config"), XDG_CACHE_HOME: join(home.root, "cache"), XDG_DATA_HOME: join(home.root, "share"), XDG_SESSION_TYPE: "x11" }),
  };
}

const running = new Set();
const note = (pid, alive) => {
  if (alive) running.add(pid);
  else running.delete(pid);
  parentPort?.postMessage({ pid, alive });
};
export function inOwnThread(file, workerData) {
  return new Promise((done, failed) => {
    const worker = new Worker(file, { workerData });
    worker.on("message", (message) => ("result" in message ? done(message.result) : note(message.pid, message.alive)));
    worker.once("error", failed);
    worker.once("exit", () => failed(new Error("the case's thread ended without a result")));
  });
}
export function stopAll() {
  for (const pid of running) try { process.kill(-pid, "SIGKILL"); } catch {}
}

const signal = (pid) => { try { process.kill(pid, "SIGKILL"); } catch {} };

export class Ardia {
  static async start(app, home, log) {
    const refused = whyNotSafe(app);
    if (refused) throw new Error(refused);
    const env = launchEnv(home);
    const flags = ["--no-onboarding", process.platform === "darwin" ? "--disable-features=MediaRouter" : "--ozone-platform=x11"];
    const output = openSync(log, "a");
    const child = spawn(binaryOf(app), flags, { env, detached: true, stdio: ["ignore", output, output] });
    closeSync(output);
    const ardia = new Ardia(home, child);
    try {
      await ardia.connect();
    } catch (problem) {
      await ardia.kill();
      throw problem;
    }
    return ardia;
  }
  constructor(home, child) {
    Object.assign(this, { home, child, asked: 0, waiting: new Map(), ended: false });
    if (child.pid) note(child.pid, true);
    child.once("error", (problem) => { this.ended = true; this.problem = problem; });
    child.once("exit", (code, signal) => { this.ended = true; this.exit = signal ?? code; if (child.pid) note(child.pid, false); });
  }
  async connect() {
    const path = socketOf(this.home.root);
    const alive = () => {
      if (this.ended) throw new Error(`Ardia ended before it could be asked anything${this.problem ? `: ${this.problem.message}` : ""}`);
    };
    this.socket = await until(() => {
      alive();
      return new Promise((done) => {
        const made = net.createConnection(path);
        made.once("connect", () => done(made));
        made.once("error", () => done(null));
      });
    }, 60, "Ardia's control socket");
    const lost = () => {
      for (const answer of this.waiting.values()) answer({ error: { message: "the connection closed" } });
      this.waiting.clear();
    };
    this.socket.on("error", lost).on("close", lost);
    let text = "";
    this.socket.on("data", (chunk) => {
      const lines = (text + chunk).split("\n");
      text = lines.pop();
      for (const line of lines.filter((one) => one.trim())) {
        const reply = JSON.parse(line);
        this.waiting.get(reply.id)?.(reply);
        this.waiting.delete(reply.id);
      }
    });
    await waitForStart({ request: (method, params) => this.ask(method, params), protocol: 4, alive });
  }
  send(method, params = {}) {
    return new Promise((done) => {
      this.waiting.set(++this.asked, done);
      this.socket.write(`${JSON.stringify({ id: this.asked, method, params })}\n`);
    });
  }
  async ask(method, params, seconds = 30) {
    const late = wait(seconds * 1000).then(() => ({ error: { message: `no answer in ${seconds} s` } }));
    const reply = await Promise.race([this.send(method, params), late]);
    if (reply.error) throw Object.assign(new Error(`${method}: ${reply.error.message}`), { code: reply.error.code });
    return reply.result;
  }
  async quit() {
    await this.ask("quit").catch(() => {});
    await until(() => this.ended && processesOf(this.home.root).length === 0, 60, "the end of every Ardia process");
  }
  async kill() {
    if (this.child.pid) {
      try { process.kill(-this.child.pid, "SIGKILL"); } catch { signal(this.child.pid); }
    }
    this.socket?.destroy();
    await until(() => {
      const left = processesOf(this.home.root);
      left.forEach(signal);
      return (this.ended || !this.child.pid) && left.length === 0;
    }, 30, "the end of every killed process");
  }
}

export function copyCase(from, to) {
  mkdirSync(to, { recursive: true });
  const how = process.platform === "darwin" ? ["-Rpc"] : ["-Rp", "--reflink=auto"];
  const copied = spawnSync("cp", [...how, `${from}/.`, to], { encoding: "utf8" });
  if (copied.status !== 0) throw new Error(`couldn't copy the prepared folder: ${copied.stderr}`);
  return new Case(to);
}

export function addFiles(folder, folders, each) {
  for (let at = 0; at < folders; at += 1) {
    mkdirSync(join(folder, String(at)), { recursive: true });
    for (let file = 0; file < each; file += 1) writeFileSync(join(folder, String(at), String(file)), "made up");
  }
}
export const countFiles = (folder, folders) => {
  let count = 0;
  for (let at = 0; at < folders; at += 1) count += list(join(folder, String(at))).length;
  return count;
};

export const stamp = (folder) => list(folder).map((name) => {
  try { const { size, mtimeMs, ino } = statSync(join(folder, name)); return `${name} ${size} ${mtimeMs} ${ino}`; } catch { return name; }
}).join("\n");
