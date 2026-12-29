import { afterEach, describe, expect, test } from "bun:test";
import crypto from "node:crypto";
import fs from "node:fs";
import net from "node:net";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { commandName, hasHelpFlag } from "../src/browse/args.ts";
import { Ctx } from "../src/browse/commands/ctx.ts";
import { asksHelp, dispatch } from "../src/browse/commands/index.ts";
import { commandHelp } from "../src/browse/help.ts";
import { OVERVIEW, OVERVIEW_ALL } from "../src/browse/help-text.ts";
import { pluginVerdict } from "../src/browse/plugin-grammar.ts";
import { deriveAutoSession } from "../src/browse/session.ts";
import { subcommandFlagProblem } from "../src/browse/subcommand-flags.ts";
import type { State } from "../src/browse/state/state.ts";
import { renderAt } from "../src/help.ts";
import { parseRoute } from "../src/route.ts";
import { checkCommand } from "../src/skill-examples.ts";

const TS_DIR = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const PROGRAM = process.env["ARDIA_TS_CLI"] ?? path.join(TS_DIR, "dist", "ardia-ts");
const CORE = path.join(path.dirname(PROGRAM), "ardia-core");
const BUILT = fs.existsSync(PROGRAM) && fs.existsSync(CORE);

const cleanups: (() => void)[] = [];

afterEach(() => {
  for (const fn of cleanups.splice(0).reverse()) {
    try {
      fn();
    } catch {}
  }
});

function tempBox(): { dir: string; home: string } {
  const dir = fs.realpathSync(fs.mkdtempSync("/tmp/arhh-"));
  cleanups.push(() => fs.rmSync(dir, { recursive: true, force: true }));
  fs.chmodSync(dir, 0o700);
  const home = path.join(dir, "home");
  fs.mkdirSync(home, { mode: 0o700 });
  fs.mkdirSync(path.join(dir, "Browse"), { mode: 0o700 });
  return { dir, home };
}

function socketKey(endpointKey: string, session: string, build: string): string {
  const seed = Buffer.from(`\0${endpointKey}\0${session}\0build:${build}`, "utf8");
  return crypto.createHash("sha256").update(seed).digest("hex").slice(0, 24);
}

function listenMock(
  sockPath: string,
  onRequest: (req: Record<string, unknown>, send: (reply: Record<string, unknown>) => void) => void,
): Promise<{ seen: Record<string, unknown>[]; close: () => void }> {
  const seen: Record<string, unknown>[] = [];
  const sockets = new Set<net.Socket>();
  const server = net.createServer((socket) => {
    sockets.add(socket);
    socket.on("close", () => sockets.delete(socket));
    let buf = "";
    const send = (reply: Record<string, unknown>) => {
      if (!socket.destroyed) socket.write(`${JSON.stringify(reply)}\n`);
    };
    socket.on("data", (chunk) => {
      buf += chunk.toString("utf8");
      for (;;) {
        const nl = buf.indexOf("\n");
        if (nl < 0) break;
        const line = buf.slice(0, nl);
        buf = buf.slice(nl + 1);
        if (!line.trim()) continue;
        const req = JSON.parse(line) as Record<string, unknown>;
        seen.push(req);
        onRequest(req, send);
      }
    });
  });
  return new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(sockPath, () => {
      fs.chmodSync(sockPath, 0o600);
      const close = () => {
        server.close();
        for (const s of sockets) s.destroy();
        server.unref();
      };
      cleanups.push(close);
      resolve({ seen, close });
    });
  });
}

async function runBin(
  args: string[],
  env: Record<string, string>,
  opts: { cwd?: string; stdinLines?: string[] } = {},
): Promise<{ status: number; stdout: string; stderr: string }> {
  const proc = Bun.spawn([PROGRAM, ...args], {
    env: {
      PATH: process.env["PATH"] ?? "/usr/bin:/bin",
      LANG: "C.UTF-8",
      LC_ALL: "C.UTF-8",
      ...env,
    },
    ...(opts.cwd !== undefined ? { cwd: opts.cwd } : {}),
    stdin: opts.stdinLines ? Buffer.from(`${opts.stdinLines.join("\n")}\n`, "utf8") : "ignore",
    stdout: "pipe",
    stderr: "pipe",
  });
  const [status, stdout, stderr] = await Promise.all([
    proc.exited,
    new Response(proc.stdout).text(),
    new Response(proc.stderr).text(),
  ]);
  return { status, stdout, stderr };
}

function minimalCtx(): Ctx {
  return new Ctx({} as State, {}, "/", {}, null, "help");
}

describe("layered CLI --help hierarchy", () => {
  test("ardia browse --help leads with the 3-layer mental model and stays concise", () => {
    const overview = commandHelp(undefined);
    expect(overview).toBe(OVERVIEW);
    expect(overview.split("\n").length).toBeLessThan(70);
    expect(overview).toContain("Primary (multi-step & agents):");
    expect(overview).toContain("repl [file.js | '<code>']");
    expect(overview).toContain("script [file.js]");
    expect(overview.indexOf("script [file.js]")).toBeLessThan(overview.indexOf("repl [file.js"));
    expect(overview).toContain("Core CLI:");
    for (const verb of ["here", "open", "snapshot", "read", "click", "fill", "screenshot", "wait", "tab", "cdp", "close", "form", "query"]) {
      expect(overview).toContain(verb);
    }
    expect(overview).toContain("--help-all");
    expect(overview).toContain("help --all");
  });

  test("ardia browse --help-all and help --all print the full categorized command catalog", () => {
    const full = commandHelp("--all");
    expect(full).toBe(OVERVIEW_ALL);
    expect(commandHelp("--help-all")).toBe(OVERVIEW_ALL);
    expect(commandHelp(undefined, true)).toBe(OVERVIEW_ALL);
    for (const section of ["Primary", "Core Commands:", "Input:", "Forms & Extract:", "DevTools:", "Storage & Auth:", "Recording & Flows:", "Session & Tabs:"]) {
      expect(full).toContain(section);
    }
    expect(commandName(["--help-all"])).toBe("help");
    expect(commandName(["--session", "test", "--help-all"])).toBe("help");
    expect(commandName(["--port", "19999", "--session", "test", "--help-all"])).toBe("help");
    expect(commandName(["--json", "--help-all"])).toBe("help");
    expect(commandName(["help", "--all"])).toBe("help");
    expect(checkCommand("ardia browse --help-all")).toEqual([]);
    expect(checkCommand("ardia browse help --all")).toEqual([]);
    expect(checkCommand("ardia --help-all")).toEqual([]);
  });

  test("ardia browse <cmd> --help still prints detailed help for every command", () => {
    expect(commandHelp("read")).toContain("--tabs | --js | --fetch");
    expect(commandHelp("read-urls")).toContain("ardia browse read-urls");
    expect(commandHelp("cdp")).toContain("ardia browse cdp <Domain.method>");
    expect(commandHelp("network")).toContain("ardia browse network requests");
  });

  test("top-level ardia --help groups Core and More commands, and --help-all expands all", () => {
    const compact = renderAt(80);
    expect(compact).toBeDefined();
    expect(compact).toContain("core commands:");
    expect(compact).toContain("more commands:");
    expect(compact).toContain("--help-all");
    for (const core of ["browse", "computer", "tabs", "notes", "config", "mcp", "skills", "call"]) {
      expect(compact).toContain(`  ${core}`);
    }
    const expanded = renderAt(80, true);
    expect(expanded).toBeDefined();
    expect(expanded!.length).toBeGreaterThan(compact!.length);
    for (const extra of ["repl", "windows", "groups", "pinned", "history", "hooks", "scripts", "theme", "plugins", "guide"]) {
      expect(expanded).toContain(`  ${extra}`);
    }
    expect(parseRoute(["--help-all"])).toEqual({ kind: "help", all: true });
    expect(parseRoute(["--help"])).toEqual({ kind: "help" });
  });

  test("hasHelpFlag, asksHelp, subcommandFlagProblem, and pluginVerdict recognize --help-all", () => {
    expect(hasHelpFlag(["open", "--help-all"])).toBe(true);
    expect(hasHelpFlag(["fill", "--help-all"])).toBe(true);
    expect(hasHelpFlag(["keyboard", "--help-all"])).toBe(true);
    expect(hasHelpFlag(["repl", "--help-all"])).toBe(true);
    expect(hasHelpFlag(["wait", "--regex", "foo", "--help-all"])).toBe(true);
    expect(hasHelpFlag(["wait", "--text", "--help-all", "#status"])).toBe(false);
    expect(hasHelpFlag(["wait", "--regex", "--help-all", "--", "#status"])).toBe(false);
    expect(hasHelpFlag(["fill", "#name", "--help-all"])).toBe(false);
    expect(hasHelpFlag(["fill", "-s", "#name", "--help-all"])).toBe(false);
    expect(hasHelpFlag(["fill", "--selector=#name", "--help-all"])).toBe(false);
    expect(hasHelpFlag(["fill", "--", "--help-all"])).toBe(false);
    expect(hasHelpFlag(["open", "--", "--help-all"])).toBe(false);
    expect(hasHelpFlag(["type", "#q", "--help-all"])).toBe(false);
    expect(hasHelpFlag(["keyboard", "inserttext", "--help-all"])).toBe(false);
    expect(hasHelpFlag(["keyboard", "type", "--help-all"])).toBe(false);

    expect(asksHelp("open", ["--help-all"])).toBe(true);
    expect(asksHelp("keyboard", ["--help-all"])).toBe(true);
    expect(asksHelp("keyboard", ["inserttext", "--help-all"])).toBe(false);
    expect(asksHelp("keyboard", ["type", "--help-all"])).toBe(false);
    expect(asksHelp("network", ["requests", "--help-all"])).toBe(true);
    expect(asksHelp("script", ["--repl", "--help-all"])).toBe(true);
    expect(asksHelp("script", ["--repl", "--help"])).toBe(true);
    expect(asksHelp("script", ["--help-all=true"])).toBe(true);
    expect(asksHelp("script", ["--help=on"])).toBe(true);
    expect(asksHelp("script", ["--help-all=false"])).toBe(false);
    expect(asksHelp("script", ["--repl", "--file", "x.js", "--help-all"])).toBe(true);
    expect(asksHelp("script", ["--repl", "--file", "--help-all"])).toBe(false);
    expect(asksHelp("script", ["-e", "--help-all"])).toBe(false);
    expect(asksHelp("script", ["--repl", "--", "--help-all"])).toBe(false);
    expect(asksHelp("open", ["https://example.test", "--help-all"])).toBe(false);
    expect(asksHelp("click", ["--", "--help-all"])).toBe(false);

    expect(subcommandFlagProblem("perf", "trace", ["trace", "--help-all"])).toBeUndefined();
    expect(pluginVerdict(["open", "--help-all"])).toEqual({ allowed: true });
  });

  test("daemon dispatch serves --help-all, help --all, and <cmd> --help-all without unknown_command", async () => {
    const ctx = minimalCtx();

    const helpAll = await dispatch(ctx, "--help-all", []);
    expect(helpAll.text).toBe(OVERVIEW_ALL);
    expect(helpAll.data).toEqual({ help: OVERVIEW_ALL });

    const helpDashAll = await dispatch(ctx, "help", ["--all"]);
    expect(helpDashAll.text).toBe(OVERVIEW_ALL);

    const helpDashHelpAll = await dispatch(ctx, "help", ["--help-all"]);
    expect(helpDashHelpAll.text).toBe(OVERVIEW_ALL);

    const helpBare = await dispatch(ctx, "help", []);
    expect(helpBare.text).toBe(OVERVIEW);

    const helpOpen = await dispatch(ctx, "help", ["open"]);
    expect(helpOpen.text).toBe(commandHelp("open"));

    const dashHelp = await dispatch(ctx, "--help", []);
    expect(dashHelp.text).toBe(OVERVIEW);

    const shortHelp = await dispatch(ctx, "-h", []);
    expect(shortHelp.text).toBe(OVERVIEW);

    const openHelpAll = await dispatch(ctx, "open", ["--help-all"]);
    expect(openHelpAll.text).toBe(commandHelp("open"));

    const netHelpAll = await dispatch(ctx, "network", ["requests", "--help-all"]);
    expect(netHelpAll.text).toBe(commandHelp("network"));

    const replHelpAll = await dispatch(ctx, "script", ["--repl", "--help-all"]);
    expect(replHelpAll.text).toBe(commandHelp("script"));
  });
});

describe.if(BUILT)("compiled dist/ardia-ts --help-all with global flags and stdio", () => {
  test("thin client falls back to ardia-core for --help-all with --session, --port, --json, and warm daemons", async () => {
    const { dir, home } = tempBox();
    const build = "help-all-test";
    const autoSession = deriveAutoSession(dir);
    const sockToken = path.join(dir, "Browse", `${socketKey(`token:${dir}`, "test", build)}.sock`);
    const sockPort = path.join(dir, "Browse", `${socketKey("port:19999", "test", build)}.sock`);
    const sockAuto = path.join(dir, "Browse", `${socketKey(`token:${dir}`, autoSession, build)}.sock`);

    const onUnexpected = (_req: Record<string, unknown>, send: (reply: Record<string, unknown>) => void) => {
      send({ exit: 1, out: "", err: "✗ Unknown command: --help-all\n", code: "unknown_command" });
    };
    const mToken = await listenMock(sockToken, onUnexpected);
    const mPort = await listenMock(sockPort, onUnexpected);
    const mAuto = await listenMock(sockAuto, onUnexpected);

    const env = { HOME: home, ARDIA_BROWSE_BUILD: build };
    const fullCatalogCases: string[][] = [
      ["browse", "--data-dir", dir, "--session", "test", "--help-all"],
      ["browse", "--data-dir", dir, "--port", "19999", "--session", "test", "--help-all"],
      ["browse", "--data-dir", dir, "--json", "--help-all"],
      ["browse", "--data-dir", dir, "--json", "--session", "test", "--help-all"],
      ["browse", "--data-dir", dir, "--help-all"],
      ["browse", "--data-dir", dir, "help", "--all"],
      ["--json", "browse", "--data-dir", dir, "--session", "test", "--help-all"],
      ["--port", "19999", "browse", "--data-dir", dir, "--session", "test", "--help-all"],
    ];

    for (const argv of fullCatalogCases) {
      const res = await runBin(argv, env, { cwd: dir });
      expect(res.status, argv.join(" ")).toBe(0);
      expect(res.stderr, argv.join(" ")).toBe("");
      expect(res.stdout, argv.join(" ")).toBe(`${OVERVIEW_ALL}\n`);
    }

    const openHelp = await runBin(["browse", "--data-dir", dir, "--session", "test", "open", "--help-all"], env, { cwd: dir });
    expect(openHelp.status).toBe(0);
    expect(openHelp.stderr).toBe("");
    expect(openHelp.stdout).toBe(`${commandHelp("open")}\n`);

    const replHelp = await runBin(["repl", "--data-dir", dir, "--session", "test", "--help-all"], env, { cwd: dir });
    expect(replHelp.status).toBe(0);
    expect(replHelp.stderr).toBe("");
    expect(replHelp.stdout).toBe(`${commandHelp("repl")}\n`);

    expect(mToken.seen.length).toBe(0);
    expect(mPort.seen.length).toBe(0);
    expect(mAuto.seen.length).toBe(0);

    await runBin(["browse", "--data-dir", dir, "--session", "test", "fill", "#name", "--help-all"], env, { cwd: dir });
    await runBin(["browse", "--data-dir", dir, "--session", "test", "fill", "--", "--help-all"], env, { cwd: dir });
    expect(mToken.seen.length).toBe(2);
    expect(mToken.seen[0]?.["argv"]).toEqual(["fill", "#name", "--help-all"]);
    expect(mToken.seen[1]?.["argv"]).toEqual(["fill", "--", "--help-all"]);
  });

  test("thin client does not spawn a daemon for --session test --help-all on a clean data dir", async () => {
    const { dir, home } = tempBox();
    const res = await runBin(
      ["browse", "--data-dir", dir, "--session", "test", "--help-all"],
      { HOME: home, ARDIA_BROWSE_BUILD: "help-all-clean" },
      { cwd: dir },
    );
    expect(res.status).toBe(0);
    expect(res.stderr).toBe("");
    expect(res.stdout).toBe(`${OVERVIEW_ALL}\n`);
    expect(fs.readdirSync(path.join(dir, "Browse"))).toEqual([]);
  });

  test("native C stdio and TS fallback stdio handle --help-all for script, repl, and top-level help", async () => {
    const { dir, home } = tempBox();
    const build = "help-all-stdio";
    const sockPath = path.join(dir, "Browse", `${socketKey(`token:${dir}`, "shelp", build)}.sock`);
    const ctx = minimalCtx();

    await listenMock(sockPath, (req, send) => {
      const reqId = Number(req["req_id"]);
      const argv = req["argv"] as string[];
      void dispatch(ctx, argv[0] ?? "", argv.slice(1)).then(
        (result) => send({ req_id: reqId, exit: 0, out: `${result.text}\n`, err: "" }),
        (error: unknown) => send({ req_id: reqId, exit: 1, out: "", err: `✗ ${error instanceof Error ? error.message : String(error)}\n`, code: "unknown_command" }),
      );
    });

    const lines = [
      JSON.stringify({ id: 1, argv: ["script", "--help-all"] }),
      JSON.stringify({ id: 2, argv: ["repl", "--help-all"] }),
      JSON.stringify({ id: 3, argv: ["--help-all"] }),
      JSON.stringify({ id: 4, argv: ["help", "--all"] }),
      JSON.stringify({ id: 5, argv: ["open", "--help-all"] }),
      JSON.stringify({ id: 6, argv: ["script", "--help-all=true"] }),
      JSON.stringify({ id: 7, argv: ["repl", "--file", "x.js", "--help-all"] }),
      JSON.stringify({ id: 8, argv: ["keyboard", "--help-all"] }),
      JSON.stringify({ id: 9, argv: ["keyboard", "inserttext", "--help-all"] }),
    ];

    for (const extraEnv of [{} as Record<string, string>, { ARDIA_CLI_HOME: path.join(dir, "cli-home") }]) {
      const res = await runBin(
        ["browse", "--data-dir", dir, "--session", "shelp", "stdio"],
        { HOME: home, ARDIA_BROWSE_BUILD: build, ...extraEnv },
        { cwd: dir, stdinLines: lines },
      );
      expect(res.status, res.stderr).toBe(0);
      const replies = res.stdout.trim().split("\n").map((line) => JSON.parse(line) as Record<string, unknown>);
      const byId = new Map(replies.map((r) => [Number(r["id"]), r]));
      expect(byId.size).toBe(9);

      expect(byId.get(1)?.["ok"]).toBe(true);
      expect(byId.get(1)?.["out"]).toBe(`${commandHelp("script")}\n`);
      expect(byId.get(2)?.["ok"]).toBe(true);
      expect(byId.get(2)?.["out"]).toBe(`${commandHelp("script")}\n`);
      expect(byId.get(3)?.["ok"]).toBe(true);
      expect(byId.get(3)?.["out"]).toBe(`${OVERVIEW_ALL}\n`);
      expect(byId.get(4)?.["ok"]).toBe(true);
      expect(byId.get(4)?.["out"]).toBe(`${OVERVIEW_ALL}\n`);
      expect(byId.get(5)?.["ok"]).toBe(true);
      expect(byId.get(5)?.["out"]).toBe(`${commandHelp("open")}\n`);
      expect(byId.get(6)?.["ok"]).toBe(true);
      expect(byId.get(6)?.["out"]).toBe(`${commandHelp("script")}\n`);
      expect(byId.get(7)?.["ok"]).toBe(true);
      expect(byId.get(7)?.["out"]).toBe(`${commandHelp("script")}\n`);
      expect(byId.get(8)?.["ok"]).toBe(true);
      expect(byId.get(8)?.["out"]).toBe(`${commandHelp("keyboard")}\n`);
      expect(byId.get(9)?.["ok"]).toBe(false);
    }
  });
});
