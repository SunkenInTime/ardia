import { afterEach, describe, expect, spyOn, test } from "bun:test";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import "./libc-loaded.ts";
import "../src/browse/commands/all.ts";
import { hasHelpFlag } from "../src/browse/args.ts";
import { stepName } from "../src/browse/commands/batch.ts";
import { codeLine } from "../src/browse/commands/batch-line.ts";
import { Ctx } from "../src/browse/commands/ctx.ts";
import * as commandsIndex from "../src/browse/commands/index.ts";
import { parseConfig } from "../src/browse/daemon/config.ts";
import { Result } from "../src/browse/daemon/render.ts";
import { Daemon } from "../src/browse/daemon/server.ts";
import { BrowseError, StaleRef, Usage } from "../src/browse/daemon-errors.ts";
import { canonical } from "../src/browse/engine/command.ts";
import { CLIENT_RULES, commandLimit } from "../src/browse/limits.ts";
import { pluginVerdict } from "../src/browse/plugin-grammar.ts";
import * as engine from "../src/browse/engine/step.ts";
import { runHealed, runStep } from "../src/browse/engine/step.ts";
import { commandName as scriptCommandName, cmdScript, refusedCall } from "../src/browse/script/script.ts";
import { targetScope } from "../src/browse/state/state.ts";
import type { State } from "../src/browse/state/state.ts";
import { unsupportedReason } from "../src/browse/stdio-client.ts";
import { subcommandFlagProblem } from "../src/browse/subcommand-flags.ts";
import { dumps } from "../src/json.ts";
import { actCall } from "../src/mcp/tools.ts";
import { cleanup, rig } from "./m3/capture-helpers.ts";

afterEach(() => cleanup());

const PROTOTYPE_KEYS = ["toString", "constructor", "hasOwnProperty", "valueOf", "__proto__", "isPrototypeOf"];

type Seen = { name: string; argv: string[]; boundTarget: string | null; scoped: string | null; healing: boolean };

function spyDispatch(answer: (name: string, argv: string[], attempt: number) => Result | null) {
  const seen: Seen[] = [];
  const original = commandsIndex.dispatch;
  const spy = spyOn(commandsIndex, "dispatch").mockImplementation(async (sub: Ctx, name: string, argv: string[]) => {
    if (name === "batch" || name === "script") return original(sub, name, argv);
    seen.push({ name, argv: [...argv], boundTarget: sub.boundTarget, scoped: targetScope.getStore() ?? null, healing: typeof sub.options["will_heal_stale_ref"] === "function" });
    const reply = answer(name, argv, seen.filter((call) => call.name === name).length);
    if (reply === null) return original(sub, name, argv);
    return reply;
  });
  return { seen, original, restore: () => spy.mockRestore() };
}

function batchRows(result: Result): { success: boolean; error?: string | null; code?: string | null; healed?: string[]; text?: string | null }[] {
  return (result.data as { results: never[] }).results;
}

async function runBatch(ctx: Ctx, original: typeof commandsIndex.dispatch, lines: string[]): Promise<Result> {
  return original(new Ctx(ctx.state, { ...ctx.options }, ctx.cwd, ctx.env, null, "batch"), "batch", lines);
}

async function runScript(ctx: Ctx, source: string): Promise<unknown> {
  const result = await cmdScript(new Ctx(ctx.state, ctx.options, ctx.cwd, ctx.env, source, "script"), []);
  return (result.data as { value: unknown }).value;
}

async function withDaemon(state: State, run: (daemon: Daemon) => Promise<void>): Promise<void> {
  const tmp = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "ardia-kernel-")));
  fs.chmodSync(tmp, 0o700);
  const key = "a1b2c3d4e5f6a1b2c3d4e5f6";
  const config = new Map<string, unknown>([
    ["session", "kernel"],
    ["namespace", "default"],
    ["key", key],
    ["data_root", tmp],
    ["ws", null],
    ["port", null],
    ["data_dir", null],
    ["endpoint_label", "test"],
    ["idle_timeout_ms", 60000n],
    ["debug", false],
    ["no_auto_dialog", true],
    ["pin_tab", null],
    ["for_plugin", false],
    ["owner", key],
  ]);
  try {
    const daemon = new Daemon(parseConfig(dumps(config as never, "spaced")));
    (daemon as unknown as { state: State }).state = state;
    await run(daemon);
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
}

describe("one session engine behind the CLI, batch, script/repl, stdio and MCP", () => {
  test("every surface resolves a command word with the same alias table, and an Object.prototype key is never an alias", () => {
    for (const [word, expected] of [["goto", "open"], ["shot", "screenshot"], ["js", "eval"], ["snap", "snapshot"], ["click", "click"]] as const) {
      expect(canonical(word)).toBe(expected);
      expect(stepName([word, "x"])).toBe(word);
      expect(scriptCommandName([word, "x"])).toBe(expected);
      expect(actCall({ command: word }).command).toBe(word);
    }
    for (const word of PROTOTYPE_KEYS) {
      expect(canonical(word)).toBe(word);
      expect(scriptCommandName([word])).toBe("unknown command");
      expect(refusedCall([word])).toEqual({ ok: false, error: "unknown command", code: "usage" });
      expect(hasHelpFlag([word, "--help"])).toBe(true);
      expect(unsupportedReason([word], false)).toBeNull();
      expect(codeLine(`${word} --x 1`)).toBeNull();
      expect(commandLimit(word, [], 25, CLIENT_RULES)).toBe(commandLimit("click", [], 25, CLIENT_RULES));
      expect(commandLimit(word, [], 25)).toBe(commandLimit("click", [], 25));
      expect(subcommandFlagProblem(word, "list", ["--x"])).toBeUndefined();
      expect(pluginVerdict([word, "x"]).allowed).toBe(false);
    }
    expect(actCall({ command: "constructor" }).command).toBe("constructor");
  });

  test("a batch line, a script call, a kernel step and a single-shot command naming an Object.prototype key all fail as an unknown command, never a crash", async () => {
    const { ctx } = rig();
    for (const word of PROTOTYPE_KEYS) {
      const [result, error] = await runStep(ctx, [word]);
      expect(result).toBeNull();
      expect(error).toBeInstanceOf(Usage);
      expect(error?.text).toContain(`Unknown command: ${word}`);
      const rows = batchRows(await commandsIndex.dispatch(new Ctx(ctx.state, {}, ctx.cwd, ctx.env, null, "batch"), "batch", [JSON.stringify([word])]));
      expect(rows[0]?.success).toBe(false);
      expect(rows[0]?.error).toBe(error?.message);
    }
    const scripted = await runScript(ctx, `const out = []; for (const word of ${JSON.stringify(PROTOTYPE_KEYS)}) { try { await browse(word); } catch (e) { out.push(e.code); } } return out;`);
    expect(scripted).toEqual(PROTOTYPE_KEYS.map(() => "usage"));
    await withDaemon(ctx.state, async (daemon) => {
      for (const word of ["toString", "constructor"]) {
        const answer = (await daemon.execute({ argv: [word], options: {} } as never)) as unknown as [number, string, string];
        expect(answer[0]).not.toBe(0);
        expect(answer[2]).toContain(`Unknown command: ${word}`);
        expect(answer[2]).not.toContain("TypeError");
      }
    });
  });

  test("batch and script steps reach dispatch through the one kernel, which hands every step the same stale-ref healing contract", async () => {
    const { ctx } = rig();
    const spy = spyDispatch((name, argv) => new Result({ ran: name }, `✓ ${name} ${argv.join(" ")}`));
    try {
      await runBatch(ctx, spy.original, ["get text @e1", "click @e2"]);
      await runScript(ctx, 'await browse("get", "text", "@e1"); await browse("click", "@e2"); return 1;');
      expect(spy.seen.map((call) => [call.name, call.healing])).toEqual([
        ["get", true],
        ["click", true],
        ["get", true],
        ["click", true],
      ]);
    } finally {
      spy.restore();
    }
  });

  test("a successor that names the stale ref itself is reported once on both surfaces instead of being replayed", async () => {
    const { ctx } = rig();
    const spy = spyDispatch((name, argv) => {
      if (name !== "get") return null;
      const error = new StaleRef("e1", "the page redrew @e1 in place");
      error.successor = argv.includes("@e1") ? "e1" : null;
      throw error;
    });
    try {
      const rows = batchRows(await runBatch(ctx, spy.original, ["get text @e1"]));
      expect(rows[0]?.success).toBe(false);
      expect(rows[0]?.healed).toBeUndefined();
      expect(spy.seen.filter((call) => call.name === "get")).toHaveLength(1);
      spy.seen.length = 0;
      expect(await runScript(ctx, 'try { await browse("get", "text", "@e1"); } catch (e) { return e.code; }')).toBe("stale_ref");
      expect(spy.seen.filter((call) => call.name === "get")).toHaveLength(1);
    } finally {
      spy.restore();
    }
  });

  test("a read-only step retries once after its tab detached mid-read on both surfaces, and an action never does", async () => {
    const { ctx } = rig();
    const spy = spyDispatch((name, _argv, attempt) => {
      if (name !== "get" && name !== "click") return null;
      if (attempt % 2 === 1) throw new BrowseError("the tab detached while it was read", null, "tab_detached");
      return new Result({ ran: name }, `✓ ${name}`);
    });
    try {
      const rows = batchRows(await runBatch(ctx, spy.original, ["get title", "click @e2"]));
      expect(rows.map((row) => row.success)).toEqual([true, false]);
      expect(spy.seen.map((call) => call.name)).toEqual(["get", "get", "click"]);
      spy.seen.length = 0;
      const scripted = await runScript(ctx, 'const out = []; for (const call of [["get", "title"], ["click", "@e2"]]) { try { await browse(...call); out.push("ok"); } catch (e) { out.push(e.code); } } return out;');
      expect(scripted).toEqual(["ok", "tab_detached"]);
      expect(spy.seen.map((call) => call.name)).toEqual(["get", "get", "click"]);
    } finally {
      spy.restore();
    }
  });

  test("the kernel binds a step to its tab the same way for every caller: an explicit target scopes it, otherwise the caller's lane binding carries through", async () => {
    const { ctx } = rig();
    const spy = spyDispatch((name) => new Result({ ran: name }, "✓"));
    try {
      const lane = new Ctx(ctx.state, ctx.options, ctx.cwd, ctx.env, null, "get");
      lane.boundTarget = "LANE";
      await runStep(lane, ["get", "title"]);
      await runHealed(lane, ["get", "title"]);
      await runHealed(lane, ["get", "title"], { target: "T9" });
      await runHealed(ctx, ["get", "title"]);
      expect(spy.seen.map((call) => [call.boundTarget, call.scoped])).toEqual([
        ["LANE", null],
        ["LANE", null],
        ["T9", "T9"],
        [null, null],
      ]);
    } finally {
      spy.restore();
    }
  });

  test("a single-shot daemon command runs through the engine's runCommand and settles failures exactly like a kernel step", async () => {
    const { ctx } = rig();
    const engineRuns: [string, string[]][] = [];
    const realRun = engine.runCommand;
    const engineSpy = spyOn(engine, "runCommand").mockImplementation(async (sub: Ctx, name: string, words: string[]) => {
      engineRuns.push([name, [...words]]);
      return realRun(sub, name, words);
    });
    const spy = spyDispatch((name, argv) => {
      if (name !== "get") return null;
      if (argv[0] === "gone") throw new BrowseError("That tab was closed", { targetId: "T_GONE" }, "tab_detached");
      if (argv[0] === "crash") throw new TypeError("boom");
      return new Result({ ran: name }, "✓ get");
    });
    try {
      await withDaemon(ctx.state, async (daemon) => {
        const ok = (await daemon.execute({ argv: ["get", "title"], options: {} } as never)) as unknown as [number, string, string];
        expect(ok[0]).toBe(0);
        expect(ok[1]).toBe("✓ get\n");
        expect(engineRuns).toEqual([["get", ["title"]]]);
        const [, stepError] = await runStep(ctx, ["get", "gone"]);
        const gone = (await daemon.execute({ argv: ["get", "gone"], options: { json: true } } as never)) as unknown as [number, string, string];
        expect(gone[0]).not.toBe(0);
        expect(JSON.parse(gone[1])).toMatchObject({ success: false, error: stepError?.text, code: "tab_detached" });
        const crashed = (await daemon.execute({ argv: ["get", "crash"], options: {} } as never)) as unknown as [number, string, string];
        expect(crashed[0]).not.toBe(0);
        expect(crashed[2]).toContain("get failed: TypeError: boom");
        await expect(runStep(ctx, ["get", "crash"])).rejects.toThrow("boom");
      });
      expect(engineRuns.filter(([name]) => name === "get").length).toBeGreaterThanOrEqual(5);
    } finally {
      spy.restore();
      engineSpy.mockRestore();
    }
  });

  test("the engine settles a failed command preload like a failed command, and lets anything else crash", async () => {
    const { ctx } = rig();
    const [result, error] = await engine.runCommand(ctx, "get", ["title"], async () => {
      throw new BrowseError("commands are still loading", null, "daemon_busy");
    });
    expect(result).toBeNull();
    expect(error?.code).toBe("daemon_busy");
    await expect(
      engine.runCommand(ctx, "get", ["title"], async () => {
        throw new TypeError("preload broke");
      }),
    ).rejects.toThrow("preload broke");
  });

  test("async steering notices from steps inside a batch reach the agent once, after the whole command, like any single-shot command", async () => {
    const { ctx } = rig();
    const spy = spyDispatch((name) => {
      if (name !== "get") return null;
      ctx.state.onEvent("Target.targetCreated", { targetInfo: { targetId: `P${spy.seen.length}`, type: "page", url: `https://p${spy.seen.length}.test/`, title: "Popup", openerId: "TARGET" } }, null);
      return new Result({ ran: name }, "✓ get");
    });
    try {
      await withDaemon(ctx.state, async (daemon) => {
        const single = (await daemon.execute({ argv: ["get", "title"], options: {} } as never)) as unknown as [number, string, string];
        expect(single[2]).toContain("→ async browser event:");
        const batched = (await daemon.execute({ argv: ["batch", "get title", "get url"], options: {} } as never)) as unknown as [number, string, string];
        expect(batched[1]).not.toContain("async browser event");
        expect(batched[2].match(/→ 2 async browser events:/gu)).toHaveLength(1);
      });
    } finally {
      spy.restore();
    }
  });
});
