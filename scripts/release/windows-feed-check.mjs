#!/usr/bin/env node
import { createPublicKey, verify } from "node:crypto";
import { existsSync, readFileSync, realpathSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { DEFAULT_PUBLIC_KEY, DEFAULT_PUBLISHED_UNDER, MAX_MANIFEST_BYTES, openWindowsEnvelope, rawPublicKey } from "../build/windows/sign-update.mjs";

const USAGE = `usage: node scripts/release/windows-feed-check.mjs <windows-update feed> [--channel stable|nightly] [--key PEM]

Reads one windows-update feed ("ardia-windows-update 1", a newline, the 64-byte
Ed25519 signature, the manifest) and exits 0 printing "<version> <build>" only
when installed Windows apps would trust it: the signature verifies against --key
(default scripts/build/windows/windows-update.pem), the manifest passes the strict
schema update-core enforces (only version, build, x64 and arm64; each
installer only url, sha256 and bytes; installer URLs under the GitHub releases
prefix), it lists at least one installer, its version is one installed apps
can compare (major.minor.patch, up to 9 digits each, and -nightly.N on a
nightly), and on --channel stable it isn't a nightly. Anything else exits 1 with the reason on stderr.`;

export const MAX_WINDOWS_BUILD = 2 ** 53 - 1;
export const MAX_WINDOWS_INSTALLER_BYTES = 2 ** 30;
const MAX_WINDOWS_URL_BYTES = 512;
const MAX_WINDOWS_PREFIX_BYTES = 256;
const MAX_WINDOWS_VERSION_BYTES = 64;
const SIGNATURE_BYTES = 64;
const CPUS = ["x64", "arm64"];

export class WindowsFeedError extends Error {
  constructor(code, message) {
    super(message);
    this.code = code;
  }
}

const refuse = (code, message) => {
  throw new WindowsFeedError(code, message);
};
const malformed = (message) => refuse("manifest", message);

const isDigit = (byte) => byte >= 0x30 && byte <= 0x39;
const isAlphanumeric = (byte) => isDigit(byte) || (byte >= 0x41 && byte <= 0x5a) || (byte >= 0x61 && byte <= 0x7a);
const isUrlPathByte = (byte) => isAlphanumeric(byte) || ".-_+/".includes(String.fromCharCode(byte));
const isHostByte = (byte) => isAlphanumeric(byte) || byte === 0x2e || byte === 0x2d;
const allBytes = (text, test) => [...Buffer.from(text, "latin1")].every(test);

export function isAppVersion(text) {
  return typeof text === "string" && text.length <= MAX_WINDOWS_VERSION_BYTES && /^[0-9]{1,9}\.[0-9]{1,9}\.[0-9]{1,9}(-nightly\.[0-9]{1,9})?$/.test(text);
}

export function isValidWindowsVersion(text) {
  if (text.length === 0 || text.length > MAX_WINDOWS_VERSION_BYTES || !isDigit(text.charCodeAt(0))) return false;
  return allBytes(text.slice(1), (byte) => isAlphanumeric(byte) || byte === 0x2e || byte === 0x2b || byte === 0x2d);
}

function hasValidPathSegments(path) {
  if (path.includes("..") || path.includes("//") || !allBytes(path, isUrlPathByte)) return false;
  return path.split("/").every((segment) => segment !== ".");
}

function isValidPort(port) {
  if (port.length === 0 || port.length > 5 || port[0] === "0" || !allBytes(port, isDigit)) return false;
  const value = Number(port);
  return value >= 1 && value <= 65535;
}

export function isValidWindowsPublishedUnder(prefix) {
  if (prefix.length === 0 || prefix.length > MAX_WINDOWS_PREFIX_BYTES || !prefix.endsWith("/")) return false;
  let isHttp;
  let afterScheme;
  if (prefix.startsWith("https://")) [isHttp, afterScheme] = [false, prefix.slice(8)];
  else if (prefix.startsWith("http://")) [isHttp, afterScheme] = [true, prefix.slice(7)];
  else return false;
  const slash = afterScheme.indexOf("/");
  if (slash < 0) return false;
  const authority = afterScheme.slice(0, slash);
  const path = afterScheme.slice(slash + 1);
  if (authority.length === 0 || path.startsWith("/") || !hasValidPathSegments(path)) return false;
  const colon = authority.indexOf(":");
  const host = colon < 0 ? authority : authority.slice(0, colon);
  if (colon >= 0 && !isValidPort(authority.slice(colon + 1))) return false;
  if (host.length === 0 || host.startsWith(".") || host.endsWith(".") || !allBytes(host, isHostByte)) return false;
  return !isHttp || ["127.0.0.1", "localhost", "10.0.2.2"].includes(host);
}

function isValidInstallerUrl(url, publishedUnder) {
  if (url.length > MAX_WINDOWS_URL_BYTES || !url.startsWith(publishedUnder)) return false;
  const rest = url.slice(publishedUnder.length);
  if (rest.length === 0 || rest.startsWith("/") || !hasValidPathSegments(rest) || !rest.endsWith(".exe")) return false;
  const stem = rest.slice(0, -4);
  const filenameStem = stem.slice(stem.lastIndexOf("/") + 1);
  return filenameStem.length > 0 && isAlphanumeric(filenameStem.charCodeAt(0));
}

class Cursor {
  constructor(bytes) {
    this.bytes = bytes;
    this.pos = 0;
  }

  peek() {
    return this.bytes[this.pos];
  }

  skipWhitespace() {
    while ([0x20, 0x09, 0x0a, 0x0d].includes(this.peek())) this.pos += 1;
  }

  expect(char) {
    if (this.peek() !== char.charCodeAt(0)) malformed(`expected ${char} at byte ${this.pos}`);
    this.pos += 1;
  }

  asciiString() {
    this.expect('"');
    const start = this.pos;
    while (this.pos < this.bytes.length) {
      const byte = this.peek();
      if (byte === 0x22) {
        this.pos += 1;
        return this.bytes.subarray(start, this.pos - 1).toString("latin1");
      }
      if (byte < 0x20 || byte > 0x7e || byte === 0x5c) malformed(`a string holds byte 0x${byte.toString(16)} at ${this.pos}`);
      this.pos += 1;
    }
    return malformed("a string never ends");
  }

  positiveInteger(max, what) {
    const first = this.peek();
    if (first === undefined || first < 0x31 || first > 0x39) malformed(`${what} isn't a whole number above 0`);
    let value = first - 0x30;
    this.pos += 1;
    while (isDigit(this.peek())) {
      value = value * 10 + (this.peek() - 0x30);
      if (value > max) malformed(`${what} is over ${max}`);
      this.pos += 1;
    }
    if ([0x2e, 0x65, 0x45].includes(this.peek())) malformed(`${what} isn't a whole number`);
    return value;
  }

  object(what, onKey) {
    this.skipWhitespace();
    this.expect("{");
    this.skipWhitespace();
    if (this.peek() === 0x7d) malformed(`${what} is empty`);
    const seen = new Set();
    for (;;) {
      this.skipWhitespace();
      const key = this.asciiString();
      if (seen.has(key)) malformed(`${what} repeats ${key}`);
      seen.add(key);
      this.skipWhitespace();
      this.expect(":");
      this.skipWhitespace();
      onKey(key);
      this.skipWhitespace();
      if (this.peek() === 0x2c) this.pos += 1;
      else if (this.peek() === 0x7d) {
        this.pos += 1;
        return;
      } else malformed(`${what} isn't followed by , or }`);
    }
  }

  installer(cpu, publishedUnder) {
    const installer = {};
    this.object(`the ${cpu} installer`, (key) => {
      if (key === "url") {
        installer.url = this.asciiString();
        if (!isValidInstallerUrl(installer.url, publishedUnder)) malformed(`the ${cpu} installer URL ${installer.url} isn't an .exe under ${publishedUnder}`);
      } else if (key === "sha256") {
        installer.sha256 = this.asciiString();
        if (!/^[0-9a-f]{64}$/.test(installer.sha256)) malformed(`the ${cpu} installer's sha256 isn't 64 lowercase hex digits`);
      } else if (key === "bytes") installer.bytes = this.positiveInteger(MAX_WINDOWS_INSTALLER_BYTES, `the ${cpu} installer's bytes`);
      else malformed(`the ${cpu} installer has an unknown key ${key}`);
    });
    for (const key of ["url", "sha256", "bytes"]) if (installer[key] === undefined) malformed(`the ${cpu} installer has no ${key}`);
    return installer;
  }
}

export function parseWindowsManifest(manifest, publishedUnder = DEFAULT_PUBLISHED_UNDER) {
  if (!isValidWindowsPublishedUnder(publishedUnder)) malformed(`${publishedUnder} isn't a prefix installers may be published under`);
  if (manifest.length > MAX_MANIFEST_BYTES) refuse("tooLarge", `the manifest is ${manifest.length} bytes, over ${MAX_MANIFEST_BYTES}`);
  try {
    new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(manifest);
  } catch {
    malformed("the manifest isn't UTF-8");
  }
  const cursor = new Cursor(Buffer.from(manifest));
  const parsed = { installers: {} };
  cursor.object("the manifest", (key) => {
    if (key === "version") {
      parsed.version = cursor.asciiString();
      if (!isValidWindowsVersion(parsed.version)) malformed(`${parsed.version} isn't a version installed apps accept`);
    } else if (key === "build") parsed.build = cursor.positiveInteger(MAX_WINDOWS_BUILD, "build");
    else if (CPUS.includes(key)) parsed.installers[key] = cursor.installer(key, publishedUnder);
    else malformed(`the manifest has an unknown key ${key}`);
  });
  cursor.skipWhitespace();
  if (cursor.pos !== manifest.length) malformed("the manifest has bytes after its object");
  if (parsed.version === undefined) malformed("the manifest has no version");
  if (parsed.build === undefined) malformed("the manifest has no build");
  return parsed;
}

export function verifyWindowsManifest(publicKey, manifest, signature, publishedUnder = DEFAULT_PUBLISHED_UNDER) {
  if (!isValidWindowsPublishedUnder(publishedUnder)) malformed(`${publishedUnder} isn't a prefix installers may be published under`);
  if (manifest.length > MAX_MANIFEST_BYTES) refuse("tooLarge", `the manifest is ${manifest.length} bytes, over ${MAX_MANIFEST_BYTES}`);
  if (signature.length !== SIGNATURE_BYTES) refuse("signature", `the signature is ${signature.length} bytes, not ${SIGNATURE_BYTES}`);
  let valid = false;
  try {
    valid = verify(null, manifest, createPublicKey(publicKey), signature);
  } catch {
    valid = false;
  }
  if (!valid) refuse("signature", "the signature doesn't verify against the release key");
  return parseWindowsManifest(manifest, publishedUnder);
}

export function checkWindowsFeed(envelope, { publicKey, channel = null, publishedUnder = DEFAULT_PUBLISHED_UNDER }) {
  let opened;
  try {
    opened = openWindowsEnvelope(envelope);
  } catch {
    refuse("envelope", "it isn't a Windows update envelope");
  }
  rawPublicKey(publicKey);
  const parsed = verifyWindowsManifest(publicKey, opened.manifest, opened.signature, publishedUnder);
  if (!CPUS.some((cpu) => parsed.installers[cpu])) refuse("kind", "the manifest lists no x64 or arm64 installer");
  if (!isAppVersion(parsed.version)) refuse("version", `installed apps can't read ${parsed.version} as an Ardia version (major.minor.patch, up to 9 digits each, and -nightly.N on a nightly)`);
  if (channel === "stable" && parsed.version.includes("nightly")) refuse("channel", `stable apps refuse the nightly ${parsed.version}`);
  return parsed;
}

export function parseArguments(argv) {
  const options = { keyPath: DEFAULT_PUBLIC_KEY, channel: null };
  const rest = [];
  for (let index = 0; index < argv.length; index += 1) {
    const flag = argv[index];
    const value = () => {
      const next = argv[index + 1];
      if (next === undefined) throw new Error(`${flag} needs a value`);
      index += 1;
      return next;
    };
    if (flag === "--key") options.keyPath = value();
    else if (flag === "--channel") {
      options.channel = value();
      if (!["stable", "nightly"].includes(options.channel)) throw new Error(`--channel is stable or nightly, not ${options.channel}`);
    } else if (flag === "-h" || flag === "--help") options.help = true;
    else if (flag.startsWith("--")) throw new Error(`unknown argument ${flag}`);
    else rest.push(flag);
  }
  if (options.help) return options;
  if (rest.length !== 1) throw new Error("pass exactly one feed");
  [options.feedPath] = rest;
  return options;
}

function main() {
  let options;
  try {
    options = parseArguments(process.argv.slice(2));
  } catch (error) {
    console.error(`windows-feed-check.mjs: ${error.message}\n\n${USAGE}`);
    process.exitCode = 64;
    return;
  }
  if (options.help) {
    console.log(USAGE);
    return;
  }
  try {
    const parsed = checkWindowsFeed(readFileSync(options.feedPath), { publicKey: readFileSync(options.keyPath), channel: options.channel });
    console.log(`${parsed.version} ${parsed.build}`);
  } catch (error) {
    console.error(`${options.feedPath}: ${error.message}`);
    process.exitCode = 1;
  }
}

if (process.argv[1] && existsSync(process.argv[1]) && realpathSync(process.argv[1]) === realpathSync(fileURLToPath(import.meta.url))) main();
