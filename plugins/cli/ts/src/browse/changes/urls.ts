import { redact } from "../../redact.ts";
import { codePointCount, headPoints } from "../../util/codepoints.ts";
import { TypedError } from "../../util/exceptions.ts";
import { decimalValue, isWordCode } from "../../util/unicode.ts";
import { hostnameOf, parseQsl, portOf, type SplitResult, unquote, urlsplit } from "../../util/url.ts";

export const MAX_PATH = 200;
const SAFE_KEY = /^[A-Za-z0-9_.[\]-]{1,40}$/;
const SENSITIVE_KEY = /code|token|pass|pwd|secret|key|sig|auth|session|cred|otp|state|nonce|ticket|jwt/iu;

function splitOrNull(url: string): SplitResult | null {
  try {
    return urlsplit(url);
  } catch (error) {
    if (error instanceof TypedError && error.type === "ValueError") return null;
    throw error;
  }
}

function portOrError(netloc: string): number | null | undefined {
  try {
    return portOf(netloc);
  } catch (error) {
    if (error instanceof TypedError && error.type === "ValueError") return undefined;
    throw error;
  }
}

function hasDigit(text: string): boolean {
  for (const point of text) if (decimalValue(point.codePointAt(0) as number) >= 0) return true;
  return false;
}

export function secretLike(segment: string): boolean {
  if (segment.includes(":") || segment.toLowerCase().includes("%3a")) return true;
  return codePointCount(segment) >= 20 && hasDigit(segment) && /[A-Za-z]/.test(segment);
}

export function cleanUrl(input: string): string {
  const url = redact(input);
  const parts = splitOrNull(url);
  if (parts === null) return "(unparseable URL)";
  const port = portOrError(parts.netloc);
  if (port === undefined) return "(unparseable URL)";
  const scheme = parts.scheme.toLowerCase();
  if (!["http", "https", "ws", "wss"].includes(scheme)) return scheme ? `${scheme}:…` : "(no URL)";
  let host = hostnameOf(parts.netloc) ?? "";
  if (host.includes(":")) host = `[${host}]`;
  const netloc = host + (port !== null ? `:${port}` : "");
  let path = (parts.path || "/").split("/").map((segment) => (secretLike(segment) ? "…" : segment)).join("/");
  if (codePointCount(path) > MAX_PATH) path = `${headPoints(path, MAX_PATH)}…`;
  const keys = parseQsl(parts.query, true).map(([name, value]) => (SAFE_KEY.test(name) ? name : "…") + (value ? "=…" : ""));
  return `${scheme}://${netloc}${path}` + (keys.length ? `?${keys.join("&")}` : "");
}

export const UNQUOTE_ROUNDS = 3;

export function fullyUnquoted(text: string): string {
  let out = text;
  for (let round = 0; round < UNQUOTE_ROUNDS && out.includes("%"); round += 1) {
    const next = unquote(out);
    if (next === out) break;
    out = next;
  }
  return out;
}

function hidesSensitiveAssignment(text: string): boolean {
  return fullyUnquoted(text)
    .split(/[&;?#]/u)
    .some((pair) => {
      const at = pair.indexOf("=");
      return at >= 0 && pair.slice(at + 1) !== "" && SENSITIVE_KEY.test(pair.slice(0, at));
    });
}

export function maskedPair(part: string): string {
  const at = part.indexOf("=");
  if (at < 0) return hidesSensitiveAssignment(part) ? "…" : part;
  const name = part.slice(0, at);
  const value = part.slice(at + 1);
  if (value && (SENSITIVE_KEY.test(fullyUnquoted(name)) || hidesSensitiveAssignment(value))) return `${name}=…`;
  return part;
}

const NETWORK_SCHEMES = new Set(["http", "https", "ws", "wss"]);
const SECRET_PATH_MARKERS = new Set([
  "reset",
  "reset-password",
  "password-reset",
  "invite",
  "invitations",
  "token",
  "tokens",
  "magic",
  "magic-link",
  "verify",
  "confirm",
  "activate",
  "unsubscribe",
]);

function isSecretPathSegment(segment: string, prev: string): boolean {
  if (!segment) return false;
  if (secretLike(segment)) return true;
  if (!SECRET_PATH_MARKERS.has(prev.toLowerCase())) return false;
  return codePointCount(segment) >= 8 && hasDigit(segment) && /[A-Za-z]/.test(segment);
}

function maskedPathQueryFragment(parts: SplitResult, maskPathTokens = false): string {
  const segments = parts.path.split("/");
  const path = segments
    .map((segment, idx) => {
      const prev = idx > 0 ? (segments[idx - 1] as string).split(";")[0] ?? "" : "";
      return segment
        .split(";")
        .map((part, at) => (at === 0 ? (maskPathTokens && isSecretPathSegment(part, prev) ? "…" : part) : maskedPair(part)))
        .join(";");
    })
    .join("/");
  const query = parts.query.split("&").filter((part) => part).map(maskedPair).join("&");
  const fragment = fullyUnquoted(parts.fragment).includes("=") ? "…" : parts.fragment;
  return path + (query ? `?${query}` : "") + (fragment ? `#${fragment}` : "");
}

function maskedNetloc(raw: string): string | null {
  const port = portOrError(raw);
  if (port === undefined) return null;
  let netloc = hostnameOf(raw) ?? "";
  if (netloc.includes(":")) netloc = `[${netloc}]`;
  if (port !== null) netloc += `:${port}`;
  return netloc;
}

export function maskedUrl(input: string): string {
  const url = redact(input);
  const parts = splitOrNull(url);
  if (parts === null) return "(unparseable URL)";
  if (!["http", "https"].includes(parts.scheme.toLowerCase())) return !parts.query && !parts.fragment ? url : `${parts.scheme}:…`;
  let netloc = hostnameOf(parts.netloc) ?? "";
  if (netloc.includes(":")) netloc = `[${netloc}]`;
  const port = portOf(parts.netloc);
  if (port !== null) netloc += `:${port}`;
  return `${parts.scheme}://${netloc}${maskedPathQueryFragment(parts)}`;
}

export function maskNetworkUrl(input: string): string {
  const url = redact(input);
  const parts = splitOrNull(url);
  if (parts === null) return "(unparseable URL)";
  const scheme = parts.scheme.toLowerCase();
  if (!scheme) {
    if (!parts.netloc) return maskedPathQueryFragment(parts, true);
    const netloc = maskedNetloc(parts.netloc);
    return netloc === null ? "(unparseable URL)" : `//${netloc}${maskedPathQueryFragment(parts, true)}`;
  }
  if (!NETWORK_SCHEMES.has(scheme)) return !parts.query && !parts.fragment ? url : `${parts.scheme}:…`;
  const netloc = maskedNetloc(parts.netloc);
  if (netloc === null) return "(unparseable URL)";
  return `${parts.scheme}://${netloc}${maskedPathQueryFragment(parts, true)}`;
}

export function stripInlineRefs(text: string): string {
  let out = "";
  let copied = 0;
  let at = text.indexOf(" [@e");
  while (at >= 0) {
    let end = at + 4;
    while (end < text.length) {
      const code = text.codePointAt(end) as number;
      if (decimalValue(code) < 0) break;
      end += code > 0xffff ? 2 : 1;
    }
    if (end > at + 4 && text[end] === "]") {
      out += text.slice(copied, at);
      copied = end + 1;
      at = text.indexOf(" [@e", copied);
    } else at = text.indexOf(" [@e", at + 1);
  }
  return out + text.slice(copied);
}

export function wordCount(text: string): number {
  let count = 0;
  for (const point of text) {
    const code = point.codePointAt(0) as number;
    if (code !== 0x5f && isWordCode(code)) count += 1;
  }
  return count;
}
