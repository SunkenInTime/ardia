import fs from "node:fs";
import path from "node:path";
import "./libc-loaded.ts";
import { spawnEncoder } from "../src/browse/capture/record.ts";
import { textFromBytes, tools } from "../src/browse/read/pdftext.ts";
import { Decider } from "../src/hooks/decide.ts";
import { hookFrom } from "../src/hooks/model.ts";
import { HookRunner } from "../src/hooks/runner.ts";
import { dumps, type JsonObject, type Value } from "../src/json.ts";
import { run } from "../src/proc/group.ts";
import { decodeJson } from "../src/util/json-decode.ts";

const LIMIT_S = 4;
delete process.env["DYLD_INSERT_LIBRARIES"];

const object = (value: unknown) => decodeJson(JSON.stringify(value)) as JsonObject;

function program(name: string, script: string): string {
  const file = path.join(process.env["EARLY_EXIT_FOLDER"] as string, name);
  fs.writeFileSync(file, `#!/bin/sh\n${script}\n`, { mode: 0o755 });
  return file;
}

async function shortRun(): Promise<string> {
  const ran = await run(["/bin/sh", "-c", "echo out; echo err >&2; exit 3"], { timeout: LIMIT_S });
  return `${ran.code} ${ran.stdout}${ran.stderr}`;
}

async function eventHook(): Promise<string> {
  const lines: string[] = [];
  const hook = hookFrom(object({ name: "event", on: ["tab.opened"], run: ["/bin/sh", "-c", "echo said; exit 3"], timeout: LIMIT_S }));
  const runner = new HookRunner(hook, { write: (line: string) => lines.push(line), close: () => {} }, true);
  const status = await runner.runOnce(object({ event: "tab.opened", data: {} }));
  await runner.stop();
  return `${status} ${lines[0]}`;
}

async function decidingHook(): Promise<string> {
  const lines: string[] = [];
  const hook = hookFrom(object({ name: "decide", on: "link.opening", run: ["/bin/sh", "-c", `echo '{"open":"here"}'`] }));
  const decider = new Decider({ write: (line: string) => lines.push(line), close: () => {} });
  let answered: Value | undefined;
  const answer = async (_: string, value: Value) => {
    answered = value;
    return true;
  };
  decider.handle(object({ decide: "d1", event: "link.opening", hook: "decide", revision: "r", deadline: LIMIT_S * 1000, data: { url: "https://a/" } }), new Map([["decide", ["r", hook]]]), { answer });
  await decider.running.get("d1")?.done;
  return answered === undefined ? lines.join("\n") : dumps(answered, "compact");
}

async function pdfText(): Promise<string> {
  const real = tools.osascript;
  tools.osascript = program("osascript", "echo page text");
  try {
    return await textFromBytes(Buffer.from("%PDF-1.7"));
  } finally {
    tools.osascript = real;
  }
}

async function encoder(): Promise<string> {
  const { group, stderr } = await spawnEncoder(program("ffmpeg", "echo no codec >&2; exit 3"), "/dev/null");
  return `${await group.closed} ${Buffer.concat(stderr)}`;
}

export const cases: [string, () => Promise<string>, string][] = [
  ["run", shortRun, "3 out\nerr\n"],
  ["an event hook", eventHook, "3 [event] said"],
  ["a deciding hook", decidingHook, '{"open":"here"}'],
  ["a PDF's text", pdfText, "[page 1 of 1]\npage text"],
  ["the recording's encoder", encoder, "3 no codec\n"],
];

export const outcomeOf = (work: () => Promise<string>) => work().catch((error: Error) => `${error.constructor.name}: ${error.message}`);
