import { execFile } from "node:child_process";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { promisify } from "node:util";
import { tool, type ToolSet } from "ai";
import { z } from "zod";
import { lookup } from "./lookup.js";

export const REPOSITORY = "ardia-browser/ardia";
export const REPOSITORY_URL = `https://github.com/${REPOSITORY}`;
const run = promisify(execFile);
const REF = "refs/heads/main";
const REFRESH_MS = 5 * 60_000;
const RETRY_MS = 30_000;
const MAX_CHARS = 12_000;

async function git(args: string[], cwd?: string, truncate = false, maxBuffer = 64 * 1024): Promise<string> {
  try {
    const { stdout } = await run("git", args, {
      cwd,
      env: {
        PATH: process.env.PATH,
        GIT_CONFIG_NOSYSTEM: "1",
        GIT_CONFIG_GLOBAL: "/dev/null",
        GIT_TERMINAL_PROMPT: "0",
        GIT_LITERAL_PATHSPECS: "1",
      },
      timeout: 60_000,
      maxBuffer,
    });
    return stdout;
  } catch (error) {
    const failure = error as { code?: string | number; stdout?: string };
    if (truncate && failure.code === "ERR_CHILD_PROCESS_STDIO_MAXBUFFER") {
      return failure.stdout ?? "";
    }
    if (args[0] === "grep" && failure.code === 1) return "";
    throw error;
  }
}

export class RepositoryCache {
  private directory?: string;
  private commit?: string;
  private refresh?: Promise<void>;
  private nextRefresh = 0;
  private nextMaintenance = 0;

  warm(): Promise<void> {
    if (this.refresh) return this.refresh;
    if (Date.now() >= this.nextRefresh) {
      this.refresh = this.update().finally(() => { this.refresh = undefined; });
      return this.refresh;
    }
    return Promise.resolve();
  }

  private async update(): Promise<void> {
    try {
      if (!this.directory) {
        const directory = await mkdtemp(join(tmpdir(), "ardia-bot-repo-"));
        try {
          await git(["init", "--bare", "--template="], directory);
          this.directory = directory;
        } catch (error) {
          await rm(directory, { recursive: true, force: true });
          throw error;
        }
      }
      await git(["fetch", "--depth=1", "--no-tags", "--no-auto-maintenance",
        `${REPOSITORY_URL}.git`, `+${REF}:${REF}`], this.directory);
      this.commit = (await git(["rev-parse", REF], this.directory)).trim();
      if (this.nextMaintenance && Date.now() >= this.nextMaintenance) {
        this.nextMaintenance = Date.now() + 24 * 60 * 60_000;
        await git(["gc", "--prune=1.day.ago"], this.directory).catch(() => undefined);
      }
      this.nextMaintenance ||= Date.now() + 24 * 60 * 60_000;
      this.nextRefresh = Date.now() + REFRESH_MS;
    } catch (error) {
      console.error("Failed to refresh the source cache", error instanceof Error ? error.name : "UnknownError");
      this.commit = undefined;
      this.nextRefresh = Date.now() + RETRY_MS;
    }
  }

  async close(): Promise<void> {
    await this.refresh;
    if (this.directory) await rm(this.directory, { recursive: true, force: true });
  }

  private async snapshot() {
    await this.warm();
    if (!this.directory || !this.commit) throw new Error("Source cache is unavailable");
    return { directory: this.directory, commit: this.commit };
  }

  tools(): ToolSet {
    const path = z.string().min(1).max(500).refine((value) =>
      !value.includes("\0") && value.split("/").every((part) => part && part !== ".." && part !== "."),
    );
    return {
      search_source: tool({
        description: "Search the cached public Ardia main branch for literal text. Optionally restrict to a repository-relative path.",
        inputSchema: z.object({ query: z.string().trim().min(1).max(200).regex(/^[^\r\n\0]+$/), path: path.optional() }),
        execute: ({ query, path }) => lookup("search_source", async () => {
          const { commit, directory } = await this.snapshot();
          const output = await git(["grep", "--no-recurse-submodules", "-I", "-n", "-i", "-F",
            "-m", "5", "-e", query, commit, "--", ...(path ? [path] : [])], directory, true);
          return { commit, repository: REPOSITORY_URL, matches: output.slice(0, MAX_CHARS) };
        }),
      }),
      read_source: tool({
        description: "Read a line range of a tracked source file on Ardia main. Returns a commit-pinned citation URL.",
        inputSchema: z.object({ path, start: z.number().int().min(1).max(1_000_000).default(1) }),
        execute: ({ path, start }) => lookup("read_source", async () => {
          const { commit, directory } = await this.snapshot();
          const ref = `${commit}:${path}`;
          if ((await git(["cat-file", "-t", ref], directory)).trim() !== "blob") {
            return { error: "Choose a tracked file." };
          }
          const size = Number(await git(["cat-file", "-s", ref], directory));
          if (size > 1024 * 1024) return { error: "This file exceeds the 1 MiB read limit." };
          const stdout = await git(["cat-file", "blob", ref], directory, false, 1024 * 1024);
          if (stdout.includes("\0")) return { error: "Choose a text file." };
          const lines = stdout.replace(/\n$/, "").split("\n").slice(start - 1, start + 119);
          if (!stdout || !lines.length) return { error: "The requested line is outside this file." };
          const url = `${REPOSITORY_URL}/blob/${commit}/${path.split("/").map(encodeURIComponent).join("/")}#L${start}`;
          return { url, start, text: lines.join("\n").slice(0, MAX_CHARS) };
        }),
      }),
    };
  }
}
