import type { Kdf } from "../../../../apps/vault/src/auth.ts";
import type { CryptoBackend } from "./backend.ts";
import { concat, fromBase64, fromUtf8, toBase64Url, utf8, wipe } from "./bytes.ts";

export const PROTOCOL = "acv1";
export const SCHEMA_VERSION = 1;
export const ENVELOPE_VERSION = 1;
export const KEY_BYTES = 32;
export const IV_BYTES = 12;
export const TAG_BYTES = 16;
export const SALT_BYTES = 16;
export const KDF_ITERATIONS = 600_000;
export const MIN_KDF_ITERATIONS = 600_000;
export const MAX_KDF_ITERATIONS = 10_000_000;
export const PAD_BLOCK = 256;
export const MAX_ITEM_PLAINTEXT = 48 * 1024;

export type KdfParams = Kdf;

export type AccountKeys = { authKey: Uint8Array; wrapKey: Uint8Array };

export type ItemHeader = { userId: string; itemId: string; version: number; kind: string };

export class VaultCryptoError extends Error {
  code: "tampered" | "format";

  constructor(code: "tampered" | "format", message: string) {
    super(message);
    this.name = "VaultCryptoError";
    this.code = code;
  }
}

export function validKdf(value: unknown): KdfParams | null {
  if (!value || typeof value !== "object") return null;
  const kdf = value as Record<string, unknown>;
  if (kdf.algorithm !== "pbkdf2-sha256") return null;
  if (!Number.isInteger(kdf.iterations)) return null;
  const iterations = kdf.iterations as number;
  if (iterations < MIN_KDF_ITERATIONS || iterations > MAX_KDF_ITERATIONS) return null;
  if (typeof kdf.salt !== "string") return null;
  try {
    const salt = fromBase64(kdf.salt);
    if (salt.length < SALT_BYTES || salt.length > 64) return null;
  } catch {
    return null;
  }
  return { algorithm: "pbkdf2-sha256", iterations, salt: kdf.salt };
}

export async function newKdf(backend: CryptoBackend, iterations = KDF_ITERATIONS): Promise<KdfParams> {
  const salt = await backend.random(SALT_BYTES);
  return { algorithm: "pbkdf2-sha256", iterations, salt: toBase64Url(salt) };
}

export async function deriveAccountKeys(backend: CryptoBackend, password: string, kdf: KdfParams): Promise<AccountKeys> {
  const checked = validKdf(kdf);
  if (!checked) throw new VaultCryptoError("format", "the account's key settings aren't valid");
  if (!password) throw new VaultCryptoError("format", "enter your master password");
  const secret = utf8(password.normalize("NFKC"));
  const salt = fromBase64(checked.salt);
  const master = await backend.pbkdf2(secret, salt, checked.iterations, KEY_BYTES);
  wipe(secret);
  try {
    const authKey = await backend.hkdf(master, salt, utf8(`${PROTOCOL}/auth`), KEY_BYTES);
    const wrapKey = await backend.hkdf(master, salt, utf8(`${PROTOCOL}/wrap`), KEY_BYTES);
    return { authKey, wrapKey };
  } finally {
    wipe(master);
  }
}

export function authSecret(authKey: Uint8Array): string {
  return toBase64Url(authKey);
}

export function newVaultKey(backend: CryptoBackend): Promise<Uint8Array> {
  return backend.random(KEY_BYTES);
}

export function keyAad(userId: string, keyVersion: number): Uint8Array {
  return utf8(`${PROTOCOL}|key|${userId}|${keyVersion}|${SCHEMA_VERSION}`);
}

export function itemAad(header: ItemHeader): Uint8Array {
  return utf8(`${PROTOCOL}|item|${header.userId}|${header.itemId}|${header.version}|${header.kind}|${SCHEMA_VERSION}`);
}

export function pad(plain: Uint8Array): Uint8Array {
  const framed = plain.length + 4;
  const total = framed + ((PAD_BLOCK - (framed % PAD_BLOCK)) % PAD_BLOCK);
  const out = new Uint8Array(total);
  out[0] = (plain.length >>> 24) & 0xff;
  out[1] = (plain.length >>> 16) & 0xff;
  out[2] = (plain.length >>> 8) & 0xff;
  out[3] = plain.length & 0xff;
  out.set(plain, 4);
  return out;
}

export function unpad(padded: Uint8Array): Uint8Array {
  if (padded.length < 4) throw new VaultCryptoError("format", "the envelope is too short");
  const length = ((padded[0] << 24) | (padded[1] << 16) | (padded[2] << 8) | padded[3]) >>> 0;
  if (length > padded.length - 4) throw new VaultCryptoError("format", "the envelope's length is wrong");
  return padded.slice(4, 4 + length);
}

export async function seal(backend: CryptoBackend, key: Uint8Array, plain: Uint8Array, aad: Uint8Array): Promise<string> {
  const iv = await backend.random(IV_BYTES);
  const sealed = await backend.seal(key, iv, plain, aad);
  return toBase64Url(concat(Uint8Array.of(ENVELOPE_VERSION), iv, sealed));
}

export async function open(backend: CryptoBackend, key: Uint8Array, envelope: string, aad: Uint8Array): Promise<Uint8Array> {
  let raw: Uint8Array;
  try {
    raw = fromBase64(envelope);
  } catch {
    throw new VaultCryptoError("format", "the envelope isn't base64");
  }
  if (raw.length < 1 + IV_BYTES + TAG_BYTES || raw[0] !== ENVELOPE_VERSION) {
    throw new VaultCryptoError("format", "the envelope's version or size is wrong");
  }
  try {
    return await backend.open(key, raw.slice(1, 1 + IV_BYTES), raw.slice(1 + IV_BYTES), aad);
  } catch {
    throw new VaultCryptoError("tampered", "the envelope failed authentication");
  }
}

export function wrapVaultKey(backend: CryptoBackend, wrapKey: Uint8Array, vaultKey: Uint8Array, userId: string, keyVersion: number): Promise<string> {
  return seal(backend, wrapKey, vaultKey, keyAad(userId, keyVersion));
}

export async function unwrapVaultKey(backend: CryptoBackend, wrapKey: Uint8Array, wrapped: string, userId: string, keyVersion: number): Promise<Uint8Array> {
  const key = await open(backend, wrapKey, wrapped, keyAad(userId, keyVersion));
  if (key.length !== KEY_BYTES) throw new VaultCryptoError("format", "the vault key has the wrong size");
  return key;
}

export async function sealItem(backend: CryptoBackend, vaultKey: Uint8Array, header: ItemHeader, payload: unknown): Promise<string> {
  const plain = utf8(JSON.stringify(payload));
  if (plain.length > MAX_ITEM_PLAINTEXT) throw new VaultCryptoError("format", "the item is too large");
  const padded = pad(plain);
  wipe(plain);
  try {
    return await seal(backend, vaultKey, padded, itemAad(header));
  } finally {
    wipe(padded);
  }
}

export const OPEN_BATCH_SIZE = 128;

function parseEnvelopeParts(envelope: string): { iv: Uint8Array; ciphertext: Uint8Array } {
  let raw: Uint8Array;
  try {
    raw = fromBase64(envelope);
  } catch {
    throw new VaultCryptoError("format", "the envelope isn't base64");
  }
  if (raw.length < 1 + IV_BYTES + TAG_BYTES || raw[0] !== ENVELOPE_VERSION) {
    throw new VaultCryptoError("format", "the envelope's version or size is wrong");
  }
  return { iv: raw.slice(1, 1 + IV_BYTES), ciphertext: raw.slice(1 + IV_BYTES) };
}

function decodePaddedItem(padded: Uint8Array): unknown {
  const plain = unpad(padded);
  wipe(padded);
  try {
    return JSON.parse(fromUtf8(plain));
  } catch {
    throw new VaultCryptoError("format", "the item isn't valid JSON");
  } finally {
    wipe(plain);
  }
}

export async function openItem(backend: CryptoBackend, vaultKey: Uint8Array, header: ItemHeader, envelope: string): Promise<unknown> {
  const padded = await open(backend, vaultKey, envelope, itemAad(header));
  return decodePaddedItem(padded);
}

export type OpenedItemResult = { ok: true; value: unknown } | { ok: false; error: unknown };

export async function openItemsBatch(
  backend: CryptoBackend,
  vaultKey: Uint8Array,
  entries: Array<{ header: ItemHeader; envelope: string }>,
): Promise<OpenedItemResult[]> {
  if (!backend.openMany || entries.length <= 1) {
    const out: OpenedItemResult[] = [];
    for (const entry of entries) {
      try {
        out.push({ ok: true, value: await openItem(backend, vaultKey, entry.header, entry.envelope) });
      } catch (error) {
        out.push({ ok: false, error });
      }
    }
    return out;
  }
  const results = new Array<OpenedItemResult>(entries.length);
  const validIndices: number[] = [];
  const batch: Array<{ iv: Uint8Array; ciphertext: Uint8Array; aad: Uint8Array }> = [];
  for (let i = 0; i < entries.length; i++) {
    try {
      const parts = parseEnvelopeParts(entries[i].envelope);
      validIndices.push(i);
      batch.push({ iv: parts.iv, ciphertext: parts.ciphertext, aad: itemAad(entries[i].header) });
    } catch (error) {
      results[i] = { ok: false, error };
    }
  }
  if (batch.length > 0) {
    const opened = await backend.openMany(vaultKey, batch);
    for (let j = 0; j < validIndices.length; j++) {
      const idx = validIndices[j];
      const item = opened[j];
      if (!item.ok) {
        results[idx] = { ok: false, error: new VaultCryptoError("tampered", "the envelope failed authentication") };
        continue;
      }
      try {
        results[idx] = { ok: true, value: decodePaddedItem(item.data) };
      } catch (error) {
        results[idx] = { ok: false, error };
      }
    }
  }
  return results;
}

export const TOMBSTONE_MARK = "acv1-tombstone";

export type Tombstone = { tombstone: typeof TOMBSTONE_MARK; deletedAt: number };

export function isTombstone(value: unknown): value is Tombstone {
  return !!value && typeof value === "object" && (value as Record<string, unknown>).tombstone === TOMBSTONE_MARK;
}

export function sealTombstone(backend: CryptoBackend, vaultKey: Uint8Array, header: ItemHeader, deletedAt: number): Promise<string> {
  const tombstone: Tombstone = { tombstone: TOMBSTONE_MARK, deletedAt };
  return sealItem(backend, vaultKey, header, tombstone);
}
