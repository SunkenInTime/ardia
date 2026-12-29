import fs from "node:fs";
import { dumps, parseText, type Value } from "../../json.ts";
import { pythonOsError } from "../../printable.ts";
import { errnoOf, strerror } from "../../paths.ts";
import { reprText } from "../../util/repr.ts";
import { pyValue } from "../daemon/render.ts";
import { namedError } from "../errors.ts";

function osError(error: unknown, file: string): Error {
  const errno = errnoOf(error);
  if (!errno) return error instanceof Error ? error : new Error(String(error));
  return namedError(pythonOsError(errno), `[Errno ${errno}] ${strerror(errno)}: ${reprText(file)}`);
}

export function readTextFile(file: string): string {
  let bytes: Buffer;
  try {
    bytes = fs.readFileSync(file);
  } catch (error) {
    throw osError(error, file);
  }
  let text: string;
  try {
    text = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(bytes);
  } catch {
    throw namedError("UnicodeDecodeError", "'utf-8' codec can't decode the file: invalid utf-8");
  }
  return text.replace(/\r\n?/gu, "\n");
}

export function loadJsonText(text: string): Value {
  const value = parseText(text);
  if (value === undefined) throw namedError("JSONDecodeError", "Expecting value: line 1 column 1 (char 0)");
  return value;
}

export function writePrivateJson(file: string, value: unknown): void {
  let fd: number;
  try {
    fd = fs.openSync(file, fs.constants.O_WRONLY | fs.constants.O_CREAT | fs.constants.O_TRUNC, 0o600);
  } catch (error) {
    throw osError(error, file);
  }
  try {
    fs.writeSync(fd, dumps(pyValue(value), "indented", true));
  } finally {
    fs.closeSync(fd);
  }
}
