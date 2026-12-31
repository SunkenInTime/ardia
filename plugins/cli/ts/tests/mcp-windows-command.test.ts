import { afterEach, expect, test } from "bun:test";
import "./libc-loaded.ts";
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { type Installed, savedCommand } from "../src/mcp/command.ts";
import { MCP_HELP } from "../src/mcp/index.ts";
import { CLIENTS, configPaths, manage, type ManageArgs, outcomeLine, tomlEntry } from "../src/mcp/install.ts";

const WINDOWS = process.platform === "win32";
const windows = test.skipIf(!WINDOWS);
const SELF = "C:\\Tools\\ardia-cli-0.1.0\\bin\\ardia.exe";
const folders: string[] = [];

afterEach(() => {
  for (const folder of folders.splice(0)) rmSync(folder, { recursive: true, force: true });
});

function scratch(): string {
  const folder = realpathSync.native(mkdtempSync(join(tmpdir(), "ardia-mcp-command-")));
  folders.push(folder);
  return folder;
}

function configs(root: string) {
  return configPaths({ ARDIA_MCP_CLAUDE_CONFIG: join(root, "claude.json"), ARDIA_MCP_CODEX_CONFIG: join(root, "codex", "config.toml"), ARDIA_MCP_CURSOR_CONFIG: join(root, "cursor", "mcp.json") }, root);
}

const install = (extra: Partial<ManageArgs> = {}): ManageArgs => ({ action: "install", clients: [...CLIENTS], dryRun: false, json: false, command: null, help: false, ...extra });
const installed = (self: string | null, onPath: string | null = null): Installed => ({ self, onPath: () => onPath });

function savedCommands(root: string): (string | undefined)[] {
  const paths = configs(root);
  const json = (file: string) => (JSON.parse(readFileSync(file, "utf8")) as { mcpServers: { ardia: { command: string } } }).mcpServers.ardia.command;
  return [json(paths.claude), tomlEntry(readFileSync(paths.codex, "utf8"))?.command, json(paths.cursor)];
}

test("on Windows every client gets the full path, also where a bare name was saved before", () => {
  const root = scratch();
  const paths = configs(root);
  manage(install(), paths, () => "ardia", false);
  expect(savedCommands(root)).toEqual(["ardia", "ardia", "ardia"]);
  const outcomes = manage(install(), paths, (given) => savedCommand(given, true, installed(SELF)), true);
  expect(outcomes.map((outcome) => outcome.change)).toEqual(["updated", "updated", "updated"]);
  expect(savedCommands(root)).toEqual([SELF, SELF, SELF]);
});

test("on Windows an install that can't find the command saves nothing", () => {
  const root = scratch();
  for (const command of [null, "no-such-ardia"]) {
    expect(() => manage(install({ command }), configs(root), (given) => savedCommand(given, true, installed(null)), true)).toThrow("--command");
  }
  for (const file of Object.values(configs(root))) expect(existsSync(file)).toBe(false);
});

test("macOS and Linux keep the name on PATH and any command given", () => {
  const root = scratch();
  manage(install(), configs(root), (given) => savedCommand(given, false), false);
  expect(savedCommands(root)).toEqual(["ardia", "ardia", "ardia"]);
  expect(savedCommand("./ardia", false)).toBe("./ardia");
});

test("status points out a bare name only on Windows", () => {
  const outcome = { client: "claude", name: "Claude Code", path: "/c.json", change: "unchanged", written: false, matches: true, entry: { command: "ardia", args: ["mcp"] } } as const;
  const entry = { ...outcome, entry: { command: "ardia", args: ["mcp"] } };
  expect(outcomeLine(entry, "status", false, true)).toContain("run ardia mcp install");
  expect(outcomeLine(entry, "status", false, false)).toBe("✓ Claude Code: ardia mcp (/c.json)");
  expect(outcomeLine({ ...entry, entry: { command: SELF, args: ["mcp"] } }, "status", false, true)).toBe(`✓ Claude Code: ${SELF} mcp (/c.json)`);
  expect(MCP_HELP.includes("-- ardia mcp")).toBe(!WINDOWS);
});

function launcher(folder: string, climb: string): string {
  mkdirSync(folder, { recursive: true });
  writeFileSync(join(folder, "ardia.exe"), "");
  writeFileSync(join(folder, "ardia.cmd"), `@setlocal DisableDelayedExpansion\r\n@set "ARDIA_LAUNCHER=cli/current/bin/ardia.exe"\r\n@set "ARDIA_VERSION="\r\n@set /p ARDIA_VERSION=<"%~dp0${climb}cli\\current"\r\n`);
  return join(folder, "ardia.exe");
}

function store(root: string): string {
  const self = join(root, "ProgramsV3", "cli", "0.1.0", "bin", "ardia.exe");
  mkdirSync(dirname(self), { recursive: true });
  writeFileSync(self, "");
  writeFileSync(join(root, "ProgramsV3", "cli", "current"), "0.1.0\r\n");
  return self;
}

windows("an install Ardia manages saves its launcher, which outlives updates, whatever is on PATH", () => {
  const root = scratch();
  const self = store(join(root, "ours"));
  const other = store(join(root, "other"));
  const ours = launcher(join(root, "ours", "bin"), "..\\ProgramsV3\\");
  const foreign = launcher(join(root, "other", "bin"), "..\\ProgramsV3\\");
  for (const onPath of [null, foreign, ours]) expect(savedCommand(null, true, installed(self, onPath))).toBe(ours);
  expect(savedCommand(null, true, installed(other, ours))).toBe(foreign);
});

windows("a launcher elsewhere counts only when it starts this install", () => {
  const root = scratch();
  const self = store(join(root, "ours"));
  store(join(root, "other"));
  const custom = launcher(join(root, "custom"), "..\\ours\\ProgramsV3\\");
  const foreign = launcher(join(root, "foreign"), "..\\other\\ProgramsV3\\");
  const bare = join(root, "bare", "ardia.exe");
  mkdirSync(dirname(bare));
  writeFileSync(bare, "");
  expect(savedCommand(null, true, installed(self, custom))).toBe(custom);
  for (const onPath of [null, foreign, bare]) expect(savedCommand(null, true, installed(self, onPath))).toBe(self);
});

windows("a command given by name or relative path is saved in full", () => {
  const root = scratch();
  const tool = join(root, "ardia.exe");
  writeFileSync(tool, "");
  const program = `
    const { savedCommand } = await import(${JSON.stringify(join(import.meta.dir, "..", "src", "mcp", "command.ts"))});
    console.log(JSON.stringify([savedCommand(".\\\\ardia.exe"), savedCommand("ardia"), savedCommand(null)]));
  `;
  const run = (search: string) => {
    const env = Object.fromEntries(Object.entries(process.env).filter(([name]) => name.toUpperCase() !== "PATH"));
    const ran = spawnSync(process.execPath, ["-e", program], { cwd: root, encoding: "utf8", windowsHide: true, timeout: 20_000, env: { ...env, PATH: search } });
    expect(ran.stderr).toBe("");
    return JSON.parse(ran.stdout) as (string | null)[];
  };
  expect(run("")).toEqual([tool, null, null]);
  expect(run(root)).toEqual([tool, tool, null]);
}, 60_000);
