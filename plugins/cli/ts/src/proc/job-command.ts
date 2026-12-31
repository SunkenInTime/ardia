import { spawn } from "node:child_process";
import { codeOf } from "../paths.ts";
import { WindowsJob } from "../windows.ts";
import { windowsLaunch } from "./program.ts";

export type StartReport = { started: true } | { failed: string };

const CHANNEL_VARIABLES = new Set(["NODE_CHANNEL_FD", "NODE_CHANNEL_SERIALIZATION_MODE"]);
const NOT_STARTED = 127;

function commandEnv(): NodeJS.ProcessEnv {
  return Object.fromEntries(Object.entries(process.env).filter(([name]) => !CHANNEL_VARIABLES.has(name.toUpperCase())));
}

function start(command: readonly string[], report: (message: StartReport) => void): Promise<number> {
  return new Promise((resolve) => {
    let reported = false;
    const failed = (error: unknown) => {
      if (reported) return;
      reported = true;
      report({ failed: codeOf(error) ?? "EIO" });
      resolve(NOT_STARTED);
    };
    const launch = windowsLaunch(command[0] as string, command.slice(1));
    if (launch === null) return failed({ code: "ENOENT" });
    try {
      const child = spawn(launch.file, launch.args, { stdio: "inherit", windowsHide: true, windowsVerbatimArguments: launch.verbatim, env: commandEnv() });
      child.once("error", failed);
      child.once("exit", (code) => resolve(code ?? 1));
      if (child.pid === undefined) return;
      reported = true;
      report({ started: true });
    } catch (error) {
      failed(error);
    }
  });
}

export async function runJobCommand(name: string | undefined, command: readonly string[]): Promise<number> {
  if (process.send === undefined || !name || command.length === 0 || !WindowsJob.waitForMembership(name)) return NOT_STARTED;
  const released = new Promise<void>((resolve) => process.once("disconnect", resolve));
  const status = await start(command, (message) => process.send?.(message));
  await released;
  return status;
}
