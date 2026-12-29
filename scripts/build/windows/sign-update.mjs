#!/usr/bin/env node
import { execFileSync } from "node:child_process";
import { createHash, createPrivateKey, createPublicKey, generateKeyPairSync, sign, verify } from "node:crypto";
import { createReadStream, existsSync, realpathSync } from "node:fs";
import { lstat, readFile, rm, writeFile } from "node:fs/promises";
import { basename, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const USAGE = `usage: node scripts/build/windows/sign-update.mjs --manifest FILE (--key PEM | --ephemeral-key-out PUB_PEM) [--public-key PEM] [--verify-bin BIN] [--published-under PREFIX] [--package-dir DIR]
       node scripts/build/windows/sign-update.mjs --release-dir DIR --version V (--key PEM | --ephemeral-key-out PUB_PEM) [--public-key PEM] [--verify-bin BIN]

Signs windows-update.json into windows-update.json.sig (raw 64-byte Ed25519
signature over the exact manifest bytes). --key is a PKCS#8 Ed25519 private key
PEM whose public half must match --public-key (default
scripts/build/windows/windows-update.pem). --ephemeral-key-out generates a throwaway
Ed25519 keypair for dry-run self-checks and writes its public PEM to PUB_PEM.
When --verify-bin is given, self-verifies the manifest (and installers in
--package-dir, if passed) for x64 and arm64 with ardia-update-verify.

--release-dir first writes DIR/windows-update.json for release V from the
Release workflow's Windows files in DIR: Ardia.build.json (whose version must
be V) and each Ardia-V-windows-<cpu>-setup.exe, listed at
<prefix>vV/Ardia-V-windows-<cpu>-setup.exe with its SHA-256 and size. It then
signs it as above, checking those installers with --verify-bin, and writes
DIR/windows-update.feed: the one file installed apps read, "ardia-windows-update 1"
and a newline, the 64-byte signature, then the manifest bytes.`;

export const MAX_MANIFEST_BYTES = 64 * 1024;
export const DEFAULT_PUBLIC_KEY = fileURLToPath(new URL("./windows-update.pem", import.meta.url));
export const DEFAULT_PUBLISHED_UNDER = "https://github.com/ardia-browser/ardia/releases/download/";
export const WINDOWS_ENVELOPE_MAGIC = "ardia-windows-update 1\n";
const SIGNATURE_BYTES = 64;
const CPUS = ["x64", "arm64"];

async function regularFile(path, what) {
  const info = await lstat(path).catch((error) => {
    if (error.code === "ENOENT") throw new Error(`${what} does not exist: ${path}`);
    throw error;
  });
  if (!info.isFile()) throw new Error(`${what} is not a regular file: ${path}`);
  return info;
}

export function rawPublicKey(key) {
  const der = createPublicKey(key).export({ type: "spki", format: "der" });
  const prefix = Buffer.from("302a300506032b6570032100", "hex");
  if (der.length !== 44 || !der.subarray(0, 12).equals(prefix)) throw new Error("the key is not an Ed25519 key");
  return der.subarray(12);
}

export function signWindowsManifest(manifest, privatePem, publicPem) {
  if (!Buffer.isBuffer(manifest)) throw new Error("manifest must be a Buffer");
  if (manifest.length === 0 || manifest.length > MAX_MANIFEST_BYTES) throw new Error(`manifest is ${manifest.length} bytes, expected 1..=${MAX_MANIFEST_BYTES}`);
  const privateKey = createPrivateKey(privatePem);
  if (privateKey.asymmetricKeyType !== "ed25519") throw new Error(`the signing key is ${privateKey.asymmetricKeyType}, not ed25519`);
  if (!rawPublicKey(privateKey).equals(rawPublicKey(publicPem))) throw new Error("the signing key doesn't match the public key installs verify with");
  const signature = sign(null, manifest, privateKey);
  if (signature.length !== 64 || !verify(null, manifest, createPublicKey(publicPem), signature)) throw new Error("the signature doesn't verify");
  return signature;
}

function selfVerify({ verifyBin, publicKeyPath, manifestPath, signaturePath, publishedUnder, packageDir }) {
  const parsed = JSON.parse(execFileSync("node", ["-e", "process.stdout.write(require('fs').readFileSync(process.argv[1],'utf8'))", manifestPath], { encoding: "utf8" }));
  const present = CPUS.filter((cpu) => parsed && typeof parsed === "object" && parsed[cpu] !== undefined);
  if (present.length === 0) throw new Error("manifest lists no x64 or arm64 installer");
  for (const cpu of present) {
    const args = [
      packageDir ? "windows-package" : "windows-manifest",
      "--key",
      resolve(publicKeyPath),
      "--manifest",
      resolve(manifestPath),
      "--signature",
      resolve(signaturePath),
      "--published-under",
      publishedUnder,
      "--cpu",
      cpu,
      "--current-build",
      "0",
    ];
    if (packageDir) args.push("--package", resolve(join(packageDir, basename(new URL(parsed[cpu].url).pathname))));
    const output = execFileSync(verifyBin, args, { encoding: "utf8" });
    const last = output.trim().split(/\r?\n/).at(-1) ?? "";
    if (!last.startsWith("ok ")) throw new Error(`ardia-update-verify rejected ${cpu}: ${last}`);
  }
}

export async function writeWindowsSignature({
  manifestPath,
  keyPath,
  publicKeyPath = DEFAULT_PUBLIC_KEY,
  ephemeralKeyOut = null,
  verifyBin = null,
  publishedUnder = DEFAULT_PUBLISHED_UNDER,
  packageDir = null,
}) {
  const info = await regularFile(manifestPath, "manifest");
  if (info.size < 1 || info.size > MAX_MANIFEST_BYTES) throw new Error(`manifest is ${info.size} bytes, over ${MAX_MANIFEST_BYTES}`);
  const manifest = await readFile(manifestPath);
  const signaturePath = `${manifestPath}.sig`;
  await rm(signaturePath, { force: true });

  let verifyKeyPath = publicKeyPath;
  let signature;
  if (ephemeralKeyOut) {
    const { privateKey, publicKey } = generateKeyPairSync("ed25519");
    const publicPem = publicKey.export({ type: "spki", format: "pem" });
    const privatePem = privateKey.export({ type: "pkcs8", format: "pem" });
    await writeFile(ephemeralKeyOut, publicPem, { mode: 0o644 });
    verifyKeyPath = ephemeralKeyOut;
    signature = signWindowsManifest(manifest, privatePem, publicPem);
  } else {
    await regularFile(keyPath, "signing key");
    await regularFile(publicKeyPath, "public key");
    signature = signWindowsManifest(manifest, await readFile(keyPath), await readFile(publicKeyPath));
  }

  await writeFile(signaturePath, signature, { mode: 0o644 });
  if (verifyBin) {
    try {
      selfVerify({ verifyBin, publicKeyPath: verifyKeyPath, manifestPath, signaturePath, publishedUnder, packageDir });
    } catch (error) {
      await rm(signaturePath, { force: true });
      throw error;
    }
  }
  return { manifestPath, signaturePath, publicKeyPath: verifyKeyPath };
}

export function windowsInstallerName(version, cpu) {
  return `Ardia-${version}-windows-${cpu}-setup.exe`;
}

async function sha256Of(path) {
  const hash = createHash("sha256");
  for await (const chunk of createReadStream(path)) hash.update(chunk);
  return hash.digest("hex");
}

export async function writeWindowsManifest({ releaseDir, version, publishedUnder = DEFAULT_PUBLISHED_UNDER }) {
  if (!/^[0-9]+\.[0-9]+\.[0-9]+(-nightly\.[0-9]+)?$/.test(version ?? "")) throw new Error(`${version} is not an Ardia version`);
  const identityPath = join(releaseDir, "Ardia.build.json");
  await regularFile(identityPath, "Ardia.build.json");
  const identity = JSON.parse(await readFile(identityPath, "utf8"));
  if (identity.version !== version) throw new Error(`the Windows installers are Ardia ${identity.version}, not ${version}`);
  if (!Number.isSafeInteger(identity.build) || identity.build < 1) throw new Error(`Ardia.build.json's build ${identity.build} isn't a whole number above 0`);
  const manifest = { version, build: identity.build };
  for (const cpu of CPUS) {
    const name = windowsInstallerName(version, cpu);
    const path = join(releaseDir, name);
    if (!existsSync(path)) continue;
    const info = await regularFile(path, name);
    manifest[cpu] = { url: `${publishedUnder}v${version}/${name}`, sha256: await sha256Of(path), bytes: info.size };
  }
  if (!CPUS.some((cpu) => manifest[cpu])) throw new Error(`${releaseDir} has no ${windowsInstallerName(version, "<cpu>")}`);
  const manifestPath = join(releaseDir, "windows-update.json");
  await writeFile(manifestPath, `${JSON.stringify(manifest)}\n`, { mode: 0o644 });
  return manifestPath;
}

export function windowsEnvelope(manifest, signature) {
  if (!Buffer.isBuffer(manifest) || manifest.length === 0 || manifest.length > MAX_MANIFEST_BYTES) throw new Error("the manifest isn't 1 to 65536 bytes");
  if (!Buffer.isBuffer(signature) || signature.length !== SIGNATURE_BYTES) throw new Error("the signature isn't 64 bytes");
  return Buffer.concat([Buffer.from(WINDOWS_ENVELOPE_MAGIC), signature, manifest]);
}

export function openWindowsEnvelope(envelope) {
  const magic = Buffer.from(WINDOWS_ENVELOPE_MAGIC);
  if (!Buffer.isBuffer(envelope) || !envelope.subarray(0, magic.length).equals(magic) || envelope.length <= magic.length + SIGNATURE_BYTES) throw new Error("not a Windows update envelope");
  return { signature: envelope.subarray(magic.length, magic.length + SIGNATURE_BYTES), manifest: envelope.subarray(magic.length + SIGNATURE_BYTES) };
}

export async function writeWindowsEnvelope({ manifestPath, signaturePath, envelopePath }) {
  const envelope = windowsEnvelope(await readFile(manifestPath), await readFile(signaturePath));
  await writeFile(envelopePath, envelope, { mode: 0o644 });
  return envelopePath;
}

export function parseArguments(argv) {
  const options = { publishedUnder: DEFAULT_PUBLISHED_UNDER };
  for (let index = 0; index < argv.length; index += 1) {
    const flag = argv[index];
    const value = () => {
      const next = argv[index + 1];
      if (next === undefined || next.startsWith("--")) throw new Error(`${flag} needs a value`);
      index += 1;
      return next;
    };
    if (flag === "--manifest") options.manifestPath = resolve(value());
    else if (flag === "--key") options.keyPath = resolve(value());
    else if (flag === "--public-key") options.publicKeyPath = resolve(value());
    else if (flag === "--ephemeral-key-out") options.ephemeralKeyOut = resolve(value());
    else if (flag === "--verify-bin") options.verifyBin = resolve(value());
    else if (flag === "--published-under") options.publishedUnder = value();
    else if (flag === "--package-dir") options.packageDir = resolve(value());
    else if (flag === "--release-dir") options.releaseDir = resolve(value());
    else if (flag === "--version") options.version = value();
    else if (flag === "-h" || flag === "--help") options.help = true;
    else throw new Error(`unknown argument ${flag}`);
  }
  if (options.help) return options;
  if (options.releaseDir && options.manifestPath) throw new Error("pass --manifest or --release-dir, not both");
  if (options.releaseDir && !options.version) throw new Error("--release-dir needs --version");
  if (!options.manifestPath && !options.releaseDir) throw new Error("--manifest is required");
  if (Boolean(options.keyPath) === Boolean(options.ephemeralKeyOut)) throw new Error("pass exactly one of --key and --ephemeral-key-out");
  return options;
}

async function main() {
  let options;
  try {
    options = parseArguments(process.argv.slice(2));
  } catch (error) {
    console.error(`sign-update.mjs: ${error.message}\n\n${USAGE}`);
    process.exitCode = 64;
    return;
  }
  if (options.help) {
    console.log(USAGE);
    return;
  }
  try {
    if (options.releaseDir) {
      options.manifestPath = await writeWindowsManifest(options);
      options.packageDir = options.releaseDir;
    }
    const written = await writeWindowsSignature(options);
    if (options.releaseDir) {
      console.log(await writeWindowsEnvelope({ ...written, envelopePath: join(options.releaseDir, "windows-update.feed") }));
      return;
    }
    console.log(written.signaturePath);
  } catch (error) {
    console.error(`sign-update.mjs: ${error.message}`);
    process.exitCode = 1;
  }
}

if (process.argv[1] && existsSync(process.argv[1]) && realpathSync(process.argv[1]) === realpathSync(fileURLToPath(import.meta.url))) await main();
