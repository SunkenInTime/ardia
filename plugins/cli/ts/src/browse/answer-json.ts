import { decodeJsonBytes } from "../json-bytes.ts";
import { parseText, TooDeep, type Value } from "../json.ts";
import { decodeJson, JsonDecodeError, JsonTooDeep, JsonValueError, utf8DecodeMessage, utf8Failure } from "../util/json-decode.ts";
import { builtinCrash, PythonCrash } from "./errors.ts";

function utf8Error(bytes: Uint8Array): PythonCrash {
  const failure = utf8Failure(bytes, true);
  return builtinCrash("UnicodeDecodeError", failure === undefined ? "'utf-8' codec can't decode the answer" : utf8DecodeMessage(bytes, failure));
}

function locate(text: string, depthLimit: number): PythonCrash | undefined {
  try {
    decodeJson(text, { depthLimit, fromBytes: true });
    return undefined;
  } catch (error) {
    if (error instanceof JsonDecodeError) return new PythonCrash({ kind: "JSONDecodeError", value: "JSONDecodeError" }, `json.decoder.JSONDecodeError: ${error.message}`);
    if (error instanceof JsonTooDeep) return builtinCrash("RecursionError", error.message);
    if (error instanceof JsonValueError) return builtinCrash("ValueError", error.message);
    throw error;
  }
}

export function loadAnswer(raw: Uint8Array, depthLimit: number): Value | PythonCrash {
  const text = decodeJsonBytes(raw);
  if (text === undefined) return utf8Error(raw[0] === 0xef && raw[1] === 0xbb && raw[2] === 0xbf ? raw.subarray(3) : raw);
  try {
    const value = parseText(text, depthLimit);
    if (value !== undefined) return value;
  } catch (error) {
    if (!(error instanceof TooDeep)) throw error;
  }
  return locate(text, depthLimit) ?? builtinCrash("ValueError", "the answer isn't JSON");
}
