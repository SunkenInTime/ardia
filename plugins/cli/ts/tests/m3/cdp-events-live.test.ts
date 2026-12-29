import { afterAll, beforeAll, describe, expect, setDefaultTimeout, test } from "bun:test";
import { type ChildProcess, spawn } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import type { AddressInfo } from "node:net";
import os from "node:os";
import path from "node:path";
import { PROGRAM } from "./daemon-helpers.ts";

setDefaultTimeout(90_000);

const CHROME = process.env["ARDIA_M3_CHROME"];
const PAGE = `<!doctype html><title>Events</title><main><p id="out">waiting</p></main>
<script>window.worker = new Worker("/worker.js", { name: "w252" });</script>`;
const WORKER = "self.onmessage = (event) => postMessage(event.data);";

let root = "";
let chrome: ChildProcess | null = null;
let server: http.Server | null = null;
let site = "";
let port = 0;

function chosenPort(): number {
  try {
    const first = fs.readFileSync(path.join(root, "profile", "DevToolsActivePort"), "utf8").split("\n")[0] ?? "";
    return /^[0-9]{1,5}$/u.test(first) ? Number(first) : 0;
  } catch {
    return 0;
  }
}

function answers(): Promise<boolean> {
  return new Promise((resolve) => {
    if (port === 0) {
      resolve(false);
      return;
    }
    const request = http.get({ host: "127.0.0.1", port, path: "/json/version", timeout: 500, agent: false }, (response) => {
      response.resume();
      resolve(response.statusCode === 200);
    });
    request.on("error", () => resolve(false));
    request.on("timeout", () => request.destroy());
  });
}

function browse(args: string[], sessionLast = false): Promise<{ status: number | null; out: string; err: string }> {
  const env = { ...process.env, HOME: path.join(root, "home"), ARDIA_DATA_DIR: path.join(root, "data"), ARDIA_TELEMETRY: "off", AGENT_BROWSER_CONTENT_BOUNDARIES: "0" };
  return new Promise((resolve) => {
    const session = ["--session", "cdpevents"];
    const argv = sessionLast ? ["browse", "--port", String(port), ...args, ...session] : ["browse", "--port", String(port), ...session, ...args];
    const child = spawn(PROGRAM, argv, { env, cwd: root, stdio: ["ignore", "pipe", "pipe"] });
    let out = "";
    let err = "";
    child.stdout.on("data", (chunk: Buffer) => (out += chunk.toString("utf8")));
    child.stderr.on("data", (chunk: Buffer) => (err += chunk.toString("utf8")));
    const timer = setTimeout(() => child.kill("SIGKILL"), 80_000);
    child.on("close", (status) => {
      clearTimeout(timer);
      resolve({ status, out, err });
    });
  });
}

async function json(args: string[]): Promise<Record<string, any>> {
  const ran = await browse(["--json", ...args]);
  expect(ran.status, `${args.join(" ")}: ${ran.out}${ran.err}`).toBe(0);
  return JSON.parse(ran.out)["data"] as Record<string, any>;
}

describe.skipIf(!CHROME)("cdp events, wait, session and child sessions against headless Chrome (plugins#252)", () => {
  beforeAll(async () => {
    root = fs.mkdtempSync(path.join(os.tmpdir(), "ardia-cdp-events-"));
    fs.mkdirSync(path.join(root, "home"));
    fs.mkdirSync(path.join(root, "data"), { mode: 0o700 });
    server = http.createServer((request, response) => {
      const files: Record<string, [string, string]> = { "/page.html": ["text/html", PAGE], "/worker.js": ["text/javascript", WORKER] };
      const found = files[request.url ?? ""];
      if (found === undefined) {
        response.writeHead(404).end();
        return;
      }
      response.writeHead(200, { "content-type": found[0], "cache-control": "no-store" }).end(found[1]);
    });
    await new Promise<void>((resolve) => server?.listen(0, "127.0.0.1", resolve));
    site = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
    chrome = spawn(CHROME as string, ["--headless", "--disable-renderer-backgrounding", "--no-first-run", "--remote-debugging-port=0", `--user-data-dir=${path.join(root, "profile")}`, "about:blank"], {
      stdio: "ignore",
      detached: true,
    });
    const deadline = performance.now() + 30_000;
    while (performance.now() < deadline && !(await answers())) {
      if (port === 0) port = chosenPort();
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
    expect(await answers()).toBe(true);
    const opened = await browse(["open", `${site}/page.html`]);
    expect(opened.status, opened.err + opened.out).toBe(0);
  }, 90_000);

  afterAll(async () => {
    if (root) await browse(["close"]);
    if (chrome?.pid) {
      try {
        process.kill(-chrome.pid, "SIGKILL");
      } catch {}
    }
    server?.close();
    if (root) fs.rmSync(root, { recursive: true, force: true });
  });

  test("DOM events, which the daemon never listened for, reach cdp events and cdp wait", async () => {
    expect((await json(["cdp", "DOM.enable"]))["session"]).toBe("attached");
    await json(["cdp", "DOM.getDocument", "--param", "depth:=-1"]);
    const before = await json(["cdp", "events"]);
    expect(await browse(["eval", "document.querySelector('main').appendChild(document.createElement('section')).id = 'added'"])).toMatchObject({ status: 0 });
    const waited = await json(["cdp", "wait", "DOM.childNodeInserted", "--since", String(before["next"]), "--timeout", "10s"]);
    expect(waited["event"]["method"]).toBe("DOM.childNodeInserted");
    expect(waited["event"]["params"]["node"]["nodeName"]).toBe("SECTION");
    const listed = await json(["cdp", "events", "--match", "DOM.*"]);
    expect(listed["sessionId"]).toBeString();
    expect(listed["events"].map((event: { method: string }) => event.method)).toContain("DOM.childNodeInserted");
    const waiting = json(["cdp", "wait", "DOM.attributeModified", "--timeout", "20s"]);
    const registered = performance.now() + 15_000;
    while (performance.now() < registered && (await json(["cdp", "session"]))["waiting"] < 1) await new Promise((resolve) => setTimeout(resolve, 50));
    expect((await json(["cdp", "session"]))["waiting"]).toBe(1);
    expect(await browse(["eval", "document.querySelector('#out').setAttribute('data-x', '252')"])).toMatchObject({ status: 0 });
    const modified = await waiting;
    expect([modified["event"]["params"]["name"], modified["event"]["params"]["value"]]).toEqual(["data-x", "252"]);
    const late = await browse(["--json", "cdp", "wait", "Page.loadEventFired", "--timeout", "300ms"]);
    expect([late.status, JSON.parse(late.out)["code"]]).toEqual([1, "timeout"]);
  });

  test("a worker auto-attached through the raw session is a child cdp --cdp-session can reach, and forbidden methods stay forbidden", async () => {
    await json(["cdp", "Target.setAutoAttach", "--param", "autoAttach:=true", "--param", "waitForDebuggerOnStart:=false", "--param", "flatten:=true"]);
    let children: { sessionId: string; type: string }[] = [];
    for (let tries = 0; tries < 50 && children.length === 0; tries += 1) {
      children = (await json(["cdp", "session"]))["children"].filter((child: { type: string }) => child.type === "worker");
      if (children.length === 0) await new Promise((resolve) => setTimeout(resolve, 100));
    }
    expect(children.length).toBe(1);
    const child = children[0]?.sessionId as string;
    const late = await browse(["--json", "cdp", "session"], true);
    expect(late.status, late.err).toBe(0);
    expect(JSON.parse(late.out)["data"]["children"].map((one: { sessionId: string }) => one.sessionId)).toContain(child);
    const named = await json(["cdp", "Runtime.evaluate", "--cdp-session", child, "--param", "expression=self.name", "--param", "returnByValue:=true"]);
    expect([named["session"], named["result"]["result"]["value"]]).toEqual(["child", "w252"]);
    const crash = await browse(["cdp", "Page.crash", "--cdp-session", child]);
    expect(crash.status).not.toBe(0);
    expect(await answers()).toBe(true);
    const unknown = await browse(["--json", "cdp", "Runtime.evaluate", "--cdp-session", "NOT-A-SESSION"]);
    expect(JSON.parse(unknown.out)["code"]).toBe("not_found");
    const reset = await json(["cdp", "reset"]);
    expect(reset["detached"]).toBe(true);
    expect(await json(["cdp", "session"])).toMatchObject({ attached: false, children: [], buffered: 0 });
  });

  test("the user's tab still needs naming for a bare call", async () => {
    expect((await browse(["tab", "active"])).status).toBe(0);
    const refused = await browse(["cdp", "Page.getLayoutMetrics"]);
    expect([refused.status, refused.err]).toEqual([1, expect.stringContaining("(borrowed_tab)")]);
    expect((await browse(["open", `${site}/page.html`])).status).toBe(0);
  });
});
