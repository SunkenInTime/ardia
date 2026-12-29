import type { CryptoBackend, HashName } from "./backend.ts";

export const MAX_URI_LENGTH = 2048;
export const MIN_SECRET_BITS = 80;
const BASE32 = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

export type TotpConfig = {
  secret: string;
  algorithm: HashName;
  digits: number;
  period: number;
  issuer?: string;
  account?: string;
};

export function base32Decode(text: string): Uint8Array {
  const clean = text.toUpperCase().replace(/[\s-]/g, "").replace(/=+$/, "");
  const out: number[] = [];
  let buffer = 0;
  let bits = 0;
  for (const char of clean) {
    const value = BASE32.indexOf(char);
    if (value < 0) throw new Error("the secret isn't base32");
    buffer = ((buffer << 5) | value) & 0xffff;
    bits += 5;
    if (bits >= 8) {
      bits -= 8;
      out.push((buffer >> bits) & 0xff);
    }
  }
  return Uint8Array.from(out);
}

export function base32Encode(bytes: Uint8Array): string {
  let out = "";
  let buffer = 0;
  let bits = 0;
  for (const byte of bytes) {
    buffer = ((buffer << 8) | byte) & 0xffff;
    bits += 8;
    while (bits >= 5) {
      bits -= 5;
      out += BASE32[(buffer >> bits) & 31];
    }
  }
  if (bits > 0) out += BASE32[(buffer << (5 - bits)) & 31];
  return out;
}

function algorithmOf(raw: string | null): HashName | null {
  const name = (raw ?? "SHA1").toUpperCase().replace("-", "");
  if (name === "SHA1") return "SHA-1";
  if (name === "SHA256") return "SHA-256";
  if (name === "SHA512") return "SHA-512";
  return null;
}

function decodeComponent(text: string): string {
  try {
    return decodeURIComponent(text.replace(/\+/g, " "));
  } catch {
    return text;
  }
}

function queryOf(text: string): Map<string, string> {
  const out = new Map<string, string>();
  for (const pair of text.split("&")) {
    if (!pair) continue;
    const at = pair.indexOf("=");
    const key = decodeComponent(at < 0 ? pair : pair.slice(0, at)).toLowerCase();
    if (!out.has(key)) out.set(key, decodeComponent(at < 0 ? "" : pair.slice(at + 1)));
  }
  return out;
}

export function parseTotp(input: string, requireStrongSecret = false): TotpConfig {
  const text = input.trim();
  if (!text || text.length > MAX_URI_LENGTH) throw new Error("the code setup is empty or too long");
  let config: TotpConfig;
  if (/^otpauth:/i.test(text)) {
    const match = /^otpauth:\/\/([^/?#]+)\/([^?#]*)(?:\?([^#]*))?/i.exec(text);
    if (!match) throw new Error("the otpauth link is malformed");
    if (match[1].toLowerCase() !== "totp") throw new Error("only time-based (TOTP) codes are supported");
    const query = queryOf(match[3] ?? "");
    const label = decodeComponent(match[2]);
    const colon = label.indexOf(":");
    const labelIssuer = colon >= 0 ? label.slice(0, colon).trim() : "";
    const account = (colon >= 0 ? label.slice(colon + 1) : label).trim();
    const algorithm = algorithmOf(query.get("algorithm") ?? null);
    if (!algorithm) throw new Error("the code uses an unsupported algorithm");
    const digits = Number(query.get("digits") ?? "6");
    const period = Number(query.get("period") ?? "30");
    const issuer = query.get("issuer") || labelIssuer;
    config = { secret: query.get("secret") ?? "", algorithm, digits, period };
    if (issuer) config.issuer = issuer;
    if (account) config.account = account;
  } else {
    config = { secret: text, algorithm: "SHA-1", digits: 6, period: 30 };
  }
  if (!Number.isInteger(config.digits) || config.digits < 6 || config.digits > 8) throw new Error("codes must have 6 to 8 digits");
  if (!Number.isInteger(config.period) || config.period < 5 || config.period > 300) throw new Error("the code period must be 5 to 300 seconds");
  const secret = base32Decode(config.secret);
  if (secret.length === 0) throw new Error("the code has no secret");
  if (requireStrongSecret && secret.length * 8 < MIN_SECRET_BITS) throw new Error("the code's secret is too short");
  config.secret = base32Encode(secret);
  secret.fill(0);
  return config;
}

export function counterBytes(counter: number): Uint8Array {
  const out = new Uint8Array(8);
  let value = counter;
  for (let index = 7; index >= 0; index--) {
    out[index] = value % 256;
    value = Math.floor(value / 256);
  }
  return out;
}

export function truncate(mac: Uint8Array, digits: number): string {
  const offset = mac[mac.length - 1] & 0x0f;
  const binary = ((mac[offset] & 0x7f) << 24) | (mac[offset + 1] << 16) | (mac[offset + 2] << 8) | mac[offset + 3];
  return String(binary % 10 ** digits).padStart(digits, "0");
}

export type TotpCode = { code: string; remaining: number; period: number };

export async function totpAt(backend: CryptoBackend, config: TotpConfig, nowMs: number): Promise<TotpCode> {
  const seconds = Math.floor(nowMs / 1000);
  const counter = Math.floor(seconds / config.period);
  const secret = base32Decode(config.secret);
  try {
    const mac = await backend.hmac(config.algorithm, secret, counterBytes(counter));
    return { code: truncate(mac, config.digits), remaining: config.period - (seconds % config.period), period: config.period };
  } finally {
    secret.fill(0);
  }
}
