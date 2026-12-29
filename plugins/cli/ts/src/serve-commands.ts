import { CommandIo, jsonRequested } from "./cmdio.ts";
import { crashValue } from "./crash.ts";
import { toStderr } from "./printable.ts";
import { pythonOsError } from "./printable.ts";
import { errnoOf, strerror } from "./paths.ts";
import { Call, finish } from "./telemetry.ts";
import { CliError, PythonError } from "./util/exceptions.ts";

export type CommandRoute = { kind: "computer"; argv: string[] } | { kind: "hooks"; verb: string; argv: string[] } | { kind: "on"; argv: string[] };

async function settled(io: CommandIo, call: Call, run: () => Promise<number>): Promise<number> {
  let status: number;
  try {
    status = await run();
  } catch (error) {
    if (error instanceof CliError) {
      io.errorCode = error.errorCode;
      io.err(`ardia ${call.subcommand ? `${call.command} ${call.subcommand}` : call.command}: ${error.message}`);
      const settledStatus = io.settle(error.exitCode);
      call.noteErrorCode(io.errorCode);
      finish(call, settledStatus);
      return settledStatus;
    }
    if (!(error instanceof PythonError)) throw error;
    io.settle(1);
    toStderr(`${error.message}\n`);
    finish(call, 1, { kind: error.kind, value: crashValue(error.kind, error.text) });
    return 1;
  }
  if (io.route !== undefined) call.metrics.set("computer_route", io.route);
  if (io.exec !== undefined) {
    const shown = io.settle(0);
    finish(call, 0);
    if (shown !== 0) return shown;
    const { execDriver } = await import("./computer/cli.ts");
    try {
      execDriver(io.exec);
    } catch (error) {
      const errno = errnoOf(error);
      toStderr(`${pythonOsError(errno)}: [Errno ${errno}] ${strerror(errno)}: '${io.exec.binary}'\n`);
      return 1;
    }
  }
  status = io.settle(status);
  call.noteErrorCode(io.errorCode);
  finish(call, status);
  return status;
}

export async function serveCommand(route: CommandRoute, argv: string[]): Promise<number | undefined> {
  const call = new Call(argv);
  const io = new CommandIo(jsonRequested(argv));
  if (route.kind === "computer") {
    const { computerMain, label } = await import("./computer/cli.ts");
    call.command = "computer";
    call.subcommand = label(route.argv);
    return settled(io, call, () => computerMain(io, route.argv));
  }
  const { serveHooks } = await import("./hooks/cli.ts");
  return serveHooks(route, argv, call, io, (run) => settled(io, call, run));
}
