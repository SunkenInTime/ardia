import { osCrash } from "./crash.ts";
import { constants } from "node:os";
import { exceptionLine, inert, Output, toStderr } from "./printable.ts";
import { type Call, finish } from "./telemetry.ts";

export type Said = { status: number; out: string[]; err: string[]; raw?: string; errorCode?: string | undefined };

const BROKEN_PIPE = new Set(["EPIPE", "ESHUTDOWN"].map((name) => (constants.errno as Record<string, number>)[name]));

function complaintFailed(call: Call, errno: number): number {
  if (BROKEN_PIPE.has(errno)) {
    call.noteErrorCode("stdout_closed");
    finish(call, 141);
    return 141;
  }
  finish(call, 1, osCrash(errno));
  toStderr(exceptionLine(errno));
  return 1;
}

export async function deliver(call: Call, said: Said, json: boolean): Promise<number> {
  const out = new Output(json);
  let status = said.status;
  call.noteErrorCode(said.errorCode);
  if (said.raw !== undefined) out.write(said.raw);
  for (const line of said.out) {
    out.say(line);
    if (out.closed) break;
  }
  await out.flush(() => false);
  if (out.closed) {
    call.noteErrorCode("stdout_closed");
    status = 141;
  } else if (out.failed !== undefined) {
    finish(call, 1, osCrash(out.failed.errno));
    return out.reportCrash();
  } else {
    for (const line of said.err) {
      const errno = out.complain(line);
      if (errno !== undefined) return complaintFailed(call, errno);
    }
  }
  finish(call, status);
  return status;
}

export function usageFailure(call: Call, message: string): number {
  const errno = toStderr(`${inert(`ardia: ${message}`)}\n`);
  if (errno !== undefined) return complaintFailed(call, errno);
  finish(call, 2);
  return 2;
}
