import { constants } from "node:os";
import { call as callControl, ControlFailure, errorCode, type Failure, interrupted } from "./control.ts";
import { helpFor, ROOT } from "./argparse-env.ts";
import { render as renderHelp } from "./help.ts";
import type { Value } from "./json.ts";
import { failed, type Kind, type Listing, methodFailed, methodOf, paramsOf, type Rendered } from "./listing.ts";
import { exceptionLine, inert, Output, reportCrash, stdoutFlushFailed, toStderr, writeAll, writeAsPythonBuffers } from "./printable.ts";
import { render } from "./render.ts";
import { Call, finish } from "./telemetry.ts";
import { crashValue, osCrash } from "./crash.ts";
import { utf8 } from "./util/codepoints.ts";
import { Unsupported } from "./util/exceptions.ts";

const TOP_FLAGS = ["-h", "--help", "--help-all", "--version", "--skill"];
const LISTING_FLAGS = [...TOP_FLAGS, "--data-dir", "--json"];
const GROUPS_FLAGS = [...LISTING_FLAGS, "--window", "--profile"];
const TABS_FLAGS = [...GROUPS_FLAGS, "--flat", "--usage", "--pid"];

export function serveHelp(argv: string[], all = false): number {
  const text = renderHelp(all) ?? helpFor(ROOT);
  const call = new Call(argv);
  call.allowedFlags = TOP_FLAGS;
  const shown = utf8(inert(text));
  if (argv.length === 0) {
    const stop = writeAsPythonBuffers(shown);
    if (stop?.kind === "closed") {
      call.noteErrorCode("stdout_closed");
      finish(call, 141);
      return 141;
    }
    if (stop !== undefined) {
      finish(call, 1, osCrash(stop.errno));
      return reportCrash(stop.errno, stop.unwritten);
    }
    finish(call, 0);
    return 0;
  }
  try {
    writeAll(1, shown);
  } catch (error) {
    const exit = stdoutFlushFailed(error);
    if (exit === 141) call.noteErrorCode("stdout_closed");
    finish(call, exit === 141 ? exit : 0);
    return exit;
  }
  finish(call, 0);
  return 0;
}

function allowedFor(kind: Kind): string[] {
  if (kind === "tabs") return TABS_FLAGS;
  return kind === "groups" ? GROUPS_FLAGS : LISTING_FLAGS;
}

type Reply = { ok: true; result: Value } | { ok: false; failure: Failure };

async function ask(kind: Kind, listing: Listing): Promise<Reply> {
  try {
    return { ok: true, result: await callControl(listing.dataDir, methodOf(kind), paramsOf(kind, listing)) };
  } catch (error) {
    if (error instanceof ControlFailure) return { ok: false, failure: error.failure };
    throw error;
  }
}

function renderReply(kind: Kind, listing: Listing, reply: Reply): Rendered {
  if (reply.ok) {
    const result = reply.result;
    if ((kind === "tabs" || kind === "groups") && (typeof result === "boolean" || typeof result === "bigint")) {
      const status = typeof result === "boolean" ? (result ? 1 : 0) : Number(BigInt.asUintN(8, result));
      return { lines: [], complaint: undefined, status, errorCode: undefined };
    }
    try {
      return render(kind, listing, result);
    } catch (error) {
      if (error instanceof Unsupported) return failed(1, "invalid_value", `ardia ${kind}: Ardia returned a ${kind} entry missing a required field`);
      throw error;
    }
  }
  const failure = reply.failure;
  switch (failure.kind) {
    case "unreachable":
    case "incompatible":
    case "invalid":
      return failed(2, errorCode(failure), `ardia: ${failure.message}`);
    case "method":
      return methodFailed(kind, listing, failure.code, failure.message);
    case "interrupted":
      return failed(130, undefined, `ardia ${kind}: interrupted`);
  }
}

export async function serveListing(kind: Kind, listing: Listing, argv: string[]): Promise<number> {
  const call = new Call(argv);
  call.command = kind;
  call.allowedFlags = allowedFor(kind);
  let reply = await ask(kind, listing);
  if (interrupted()) reply = { ok: false, failure: { kind: "interrupted" } };
  const shown = renderReply(kind, listing, reply);
  const out = new Output(listing.json);
  let status = shown.status;
  call.noteErrorCode(shown.errorCode);
  for (const line of shown.lines) {
    out.say(line);
    if (out.closed) break;
  }
  await out.flush();
  if (out.interrupted) {
    status = 130;
    const errno = out.complain(`ardia ${kind}: interrupted`);
    if (errno !== undefined) return complaintFailed(call, errno);
  } else if (out.closed) {
    call.noteErrorCode("stdout_closed");
    status = 141;
  } else {
    if (out.failed !== undefined) {
      finish(call, 1, osCrash(out.failed.errno));
      return out.reportCrash();
    }
    const said = shown.crash !== undefined ? shown.crash.message : shown.complaint;
    const errno = said === undefined ? undefined : out.complain(said);
    if (errno !== undefined) return complaintFailed(call, errno);
  }
  finish(call, status, shown.crash === undefined ? undefined : { kind: shown.crash.kind, value: crashValue(shown.crash.kind, shown.crash.text) });
  return status;
}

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
