import assert from "node:assert/strict";
import { test } from "node:test";

import { fromBase64, fromUtf8, toBase64, toBase64Url, utf8 } from "../src/bytes.ts";
import { KDF_ITERATIONS, VaultCryptoError, authSecret, deriveAccountKeys, itemAad, keyAad, newKdf, newVaultKey, open, openItem, pad, sealItem, unpad, unwrapVaultKey, validKdf, wrapVaultKey } from "../src/crypto.ts";
import type { ItemHeader, KdfParams } from "../src/crypto.ts";
import { base32Decode, base32Encode, counterBytes, parseTotp, totpAt, truncate } from "../src/totp.ts";
import type { TotpConfig } from "../src/totp.ts";
import { backend, engine } from "./helpers.ts";

const KDF: KdfParams = { algorithm: "pbkdf2-sha256", iterations: KDF_ITERATIONS, salt: "c2FsdHNhbHRzYWx0c2FsdA" };
const HEADER: ItemHeader = { userId: "user-1", itemId: "item-0000000000000001", version: 1, kind: "login" };
const LOGIN = { title: "GitHub", username: "octo", password: "correct horse battery staple", urls: ["https://github.com"], updatedAt: 1 };

async function rejectsWith(work: Promise<unknown>, code: "tampered" | "format") {
  await assert.rejects(work, (error: unknown) => error instanceof VaultCryptoError && error.code === code);
}

function flipped(envelope: string, at: number): string {
  const raw = fromBase64(envelope);
  raw[at] ^= 1;
  return toBase64Url(raw);
}

test("byte helpers round-trip UTF-8 and base64 like Node does", () => {
  for (const text of ["", "plain", "pässwörd", "🔐 vault 🗝️", "\u0000\u007f\u0080߿ࠀ￿"]) {
    assert.deepEqual([...utf8(text)], [...Buffer.from(text, "utf8")]);
    assert.equal(fromUtf8(utf8(text)), text);
  }
  const bytes = Uint8Array.from({ length: 257 }, (_, n) => (n * 37) & 255);
  assert.equal(toBase64(bytes), Buffer.from(bytes).toString("base64"));
  assert.equal(toBase64Url(bytes), Buffer.from(bytes).toString("base64url"));
  assert.deepEqual([...fromBase64(Buffer.from(bytes).toString("base64url"))], [...bytes]);
  assert.throws(() => fromBase64("a$b"));
  assert.deepEqual(utf8("a"), utf8("a"));
  assert.notDeepEqual(utf8("a"), utf8("b"));
});

test("the master password derives the same auth and wrapping keys every time, and they differ", async () => {
  const first = await deriveAccountKeys(backend, "correct horse battery staple", KDF);
  const again = await deriveAccountKeys(backend, "correct horse battery staple", KDF);
  const other = await deriveAccountKeys(backend, "correct horse battery stapler", KDF);
  assert.deepEqual(first.authKey, again.authKey);
  assert.deepEqual(first.wrapKey, again.wrapKey);
  assert.notDeepEqual(first.authKey, first.wrapKey);
  assert.notDeepEqual(first.authKey, other.authKey);
  assert.equal(authSecret(first.authKey).length, 43);
  assert.ok(!authSecret(first.authKey).includes("correct"));
});

test("passwords are NFKC-normalized so the same characters typed differently unlock the vault", async () => {
  const composed = await deriveAccountKeys(backend, "café-ﬁle", KDF);
  const decomposed = await deriveAccountKeys(backend, "café-file", KDF);
  assert.deepEqual(composed.wrapKey, decomposed.wrapKey);
});

test("kdf settings are refused when weak, malformed or from an unknown algorithm", async () => {
  assert.deepEqual(validKdf(KDF), KDF);
  assert.equal(validKdf({ ...KDF, iterations: 1000 }), null);
  assert.equal(validKdf({ ...KDF, iterations: 20_000_000 }), null);
  assert.equal(validKdf({ ...KDF, algorithm: "md5" }), null);
  assert.equal(validKdf({ ...KDF, salt: "c2hvcnQ" }), null);
  assert.equal(validKdf({ ...KDF, salt: "not base64!" }), null);
  assert.equal(validKdf(null), null);
  await assert.rejects(deriveAccountKeys(backend, "x", { ...KDF, iterations: 10 }), VaultCryptoError);
  const fresh = await newKdf(backend);
  assert.deepEqual(validKdf(fresh), fresh);
  assert.notEqual((await newKdf(backend)).salt, fresh.salt);
});

test("the vault key wraps and unwraps only with the right key, user and version", async () => {
  const keys = await deriveAccountKeys(backend, "correct horse battery staple", KDF);
  const wrong = await deriveAccountKeys(backend, "wrong password entirely", KDF);
  const vaultKey = await newVaultKey(backend);
  const wrapped = await wrapVaultKey(backend, keys.wrapKey, vaultKey, "user-1", 1);
  assert.deepEqual(await unwrapVaultKey(backend, keys.wrapKey, wrapped, "user-1", 1), vaultKey);
  await rejectsWith(unwrapVaultKey(backend, wrong.wrapKey, wrapped, "user-1", 1), "tampered");
  await rejectsWith(unwrapVaultKey(backend, keys.wrapKey, wrapped, "user-2", 1), "tampered");
  await rejectsWith(unwrapVaultKey(backend, keys.wrapKey, wrapped, "user-1", 2), "tampered");
  await rejectsWith(unwrapVaultKey(backend, keys.authKey, wrapped, "user-1", 1), "tampered");
  assert.ok(!wrapped.includes(toBase64Url(vaultKey).slice(0, 12)));
});

test("an item seals to opaque ciphertext and opens back to the same payload", async () => {
  const vaultKey = await newVaultKey(backend);
  const sealed = await sealItem(backend, vaultKey, HEADER, LOGIN);
  assert.equal(fromBase64(sealed)[0], 1);
  assert.doesNotMatch(Buffer.from(fromBase64(sealed)).toString("latin1"), /octo|staple|github/i);
  assert.deepEqual(await openItem(backend, vaultKey, HEADER, sealed), LOGIN);
  assert.notEqual(await sealItem(backend, vaultKey, HEADER, LOGIN), sealed);
});

test("tampering is caught: wrong key, flipped bits, swapped item, replayed version, other user or kind", async () => {
  const vaultKey = await newVaultKey(backend);
  const sealed = await sealItem(backend, vaultKey, HEADER, LOGIN);
  await rejectsWith(openItem(backend, await newVaultKey(backend), HEADER, sealed), "tampered");
  for (const at of [1, 12, 20, fromBase64(sealed).length - 1]) await rejectsWith(openItem(backend, vaultKey, HEADER, flipped(sealed, at)), "tampered");
  await rejectsWith(openItem(backend, vaultKey, { ...HEADER, itemId: "item-0000000000000002" }, sealed), "tampered");
  await rejectsWith(openItem(backend, vaultKey, { ...HEADER, version: 2 }, sealed), "tampered");
  await rejectsWith(openItem(backend, vaultKey, { ...HEADER, userId: "user-2" }, sealed), "tampered");
  await rejectsWith(openItem(backend, vaultKey, { ...HEADER, kind: "note" }, sealed), "tampered");
  await rejectsWith(openItem(backend, vaultKey, HEADER, flipped(sealed, 0)), "format");
  await rejectsWith(openItem(backend, vaultKey, HEADER, "AQID"), "format");
  await rejectsWith(openItem(backend, vaultKey, HEADER, "not*base64"), "format");
  await rejectsWith(open(backend, vaultKey, sealed.slice(0, 40), itemAad(HEADER)), "tampered");
});

test("associated data names the protocol, user, item, version, kind and schema", () => {
  assert.equal(fromUtf8(itemAad(HEADER)), "acv1|item|user-1|item-0000000000000001|1|login|1");
  assert.equal(fromUtf8(keyAad("user-1", 3)), "acv1|key|user-1|3|1");
});

test("padding hides small differences in item size", async () => {
  const vaultKey = await newVaultKey(backend);
  const short = await sealItem(backend, vaultKey, HEADER, { ...LOGIN, password: "a" });
  const longer = await sealItem(backend, vaultKey, HEADER, { ...LOGIN, password: "a".repeat(100) });
  assert.equal(short.length, longer.length);
  assert.deepEqual([...unpad(pad(utf8("hello")))], [...utf8("hello")]);
  assert.equal(pad(new Uint8Array(252)).length, 256);
  assert.equal(pad(new Uint8Array(253)).length, 512);
  assert.throws(() => unpad(Uint8Array.of(0, 0, 1, 0)), VaultCryptoError);
  await rejectsWith(sealItem(backend, vaultKey, HEADER, { body: "x".repeat(60_000) }), "format");
});

test("the companion's crypto engine refuses unknown operations and unsafe parameters", async () => {
  await assert.rejects(engine("eval", {}), /unknown crypto operation/);
  await assert.rejects(engine("__proto__", {}), /unknown crypto operation/);
  await assert.rejects(engine("random", { length: 0 }), /whole number/);
  await assert.rejects(engine("random", { length: 5000 }), /whole number/);
  await assert.rejects(engine("pbkdf2", { password: "", salt: "", iterations: 0, length: 32 }), /whole number/);
  await assert.rejects(engine("hmac", { hash: "MD5", key: "", data: "" }), /hash must be/);
  const random = (await engine("random", { length: 32 })) as string;
  assert.equal(Buffer.from(random, "base64").length, 32);
});

const SEEDS = {
  "SHA-1": "12345678901234567890",
  "SHA-256": "12345678901234567890123456789012",
  "SHA-512": "1234567890123456789012345678901234567890123456789012345678901234",
} as const;

const RFC_6238: [number, string, string, string][] = [
  [59, "94287082", "46119246", "90693936"],
  [1111111109, "07081804", "68084774", "25091201"],
  [1111111111, "14050471", "67062674", "99943326"],
  [1234567890, "89005924", "91819424", "93441116"],
  [2000000000, "69279037", "90698825", "38618901"],
  [20000000000, "65353130", "77737706", "47863826"],
];

function config(algorithm: keyof typeof SEEDS): TotpConfig {
  return { secret: base32Encode(Buffer.from(SEEDS[algorithm])), algorithm, digits: 8, period: 30 };
}

test("RFC 6238 test vectors pass for SHA-1, SHA-256 and SHA-512", async () => {
  for (const [seconds, sha1, sha256, sha512] of RFC_6238) {
    assert.equal((await totpAt(backend, config("SHA-1"), seconds * 1000)).code, sha1, `SHA-1 at ${seconds}`);
    assert.equal((await totpAt(backend, config("SHA-256"), seconds * 1000)).code, sha256, `SHA-256 at ${seconds}`);
    assert.equal((await totpAt(backend, config("SHA-512"), seconds * 1000)).code, sha512, `SHA-512 at ${seconds}`);
  }
});

test("six-digit codes keep leading zeros and report the seconds left", async () => {
  const six = { ...config("SHA-1"), digits: 6 };
  const at = await totpAt(backend, six, 1111111109 * 1000);
  assert.equal(at.code, "081804");
  assert.equal(at.remaining, 30 - (1111111109 % 30));
  assert.equal(truncate(Uint8Array.from({ length: 20 }, () => 0), 6), "000000");
  assert.deepEqual([...counterBytes(2 ** 40 + 5)], [0, 0, 1, 0, 0, 0, 0, 5]);
});

test("base32 decodes RFC 4648 vectors and ignores case, spaces and padding", () => {
  assert.equal(Buffer.from(base32Decode("MZXW6YTBOI======")).toString(), "foobar");
  assert.equal(Buffer.from(base32Decode("mzxw 6ytb oi")).toString(), "foobar");
  assert.equal(base32Encode(Buffer.from("foobar")), "MZXW6YTBOI");
  assert.throws(() => base32Decode("MZXW1"), /base32/);
});

test("otpauth links parse issuer, account, algorithm, digits and period", () => {
  const parsed = parseTotp("otpauth://totp/GitHub:octo%40example.com?secret=JBSWY3DPEHPK3PXP&issuer=GitHub&algorithm=SHA256&digits=8&period=60");
  assert.deepEqual(parsed, { secret: "JBSWY3DPEHPK3PXP", algorithm: "SHA-256", digits: 8, period: 60, issuer: "GitHub", account: "octo@example.com" });
  const defaults = parseTotp("otpauth://totp/Example?secret=jbswy3dpehpk3pxp");
  assert.deepEqual(defaults, { secret: "JBSWY3DPEHPK3PXP", algorithm: "SHA-1", digits: 6, period: 30, account: "Example" });
  assert.equal(parseTotp("otpauth://totp/Label:me?secret=JBSWY3DPEHPK3PXP").issuer, "Label");
  assert.deepEqual(parseTotp("  JBSW Y3DP EHPK 3PXP "), { secret: "JBSWY3DPEHPK3PXP", algorithm: "SHA-1", digits: 6, period: 30 });
});

test("unsafe or unsupported code setups are refused", () => {
  assert.throws(() => parseTotp("otpauth://hotp/x?secret=JBSWY3DPEHPK3PXP&counter=1"), /time-based/);
  assert.throws(() => parseTotp("otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&digits=4"), /6 to 8/);
  assert.throws(() => parseTotp("otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&digits=9"), /6 to 8/);
  assert.throws(() => parseTotp("otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&period=1"), /period/);
  assert.throws(() => parseTotp("otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&algorithm=MD5"), /algorithm/);
  assert.throws(() => parseTotp("otpauth://totp/x"), /no secret/);
  assert.throws(() => parseTotp(`otpauth://totp/x?secret=${"A".repeat(3000)}`), /too long/);
  assert.throws(() => parseTotp(""), /empty/);
  assert.throws(() => parseTotp("JBSWY3DP", true), /too short/);
  assert.equal(parseTotp("JBSWY3DP").secret, "JBSWY3DP");
});
