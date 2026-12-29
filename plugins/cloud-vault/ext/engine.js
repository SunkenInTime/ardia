const MAX_INPUT_BYTES = 1024 * 1024;
const MAX_OPEN_BATCH = 128;
const MAX_ITERATIONS = 10_000_000;
const HASHES = new Set(["SHA-1", "SHA-256", "SHA-512"]);

function decode(text, name) {
  if (typeof text !== "string" || text.length > MAX_INPUT_BYTES * 2) throw new Error(`${name} must be base64`);
  const binary = atob(text);
  const out = new Uint8Array(binary.length);
  for (let index = 0; index < binary.length; index++) out[index] = binary.charCodeAt(index);
  return out;
}

function encode(bytes) {
  const view = new Uint8Array(bytes);
  let binary = "";
  for (let index = 0; index < view.length; index += 0x8000) {
    binary += String.fromCharCode(...view.subarray(index, index + 0x8000));
  }
  return btoa(binary);
}

function wholeNumber(value, name, min, max) {
  if (!Number.isInteger(value) || value < min || value > max) throw new Error(`${name} must be a whole number from ${min} to ${max}`);
  return value;
}

export function createEngine(crypto) {
  const subtle = crypto.subtle;
  const ops = {
    async random(args) {
      const out = new Uint8Array(wholeNumber(args.length, "length", 1, 1024));
      crypto.getRandomValues(out);
      return encode(out);
    },
    async pbkdf2(args) {
      const password = decode(args.password, "password");
      const base = await subtle.importKey("raw", password, "PBKDF2", false, ["deriveBits"]);
      password.fill(0);
      const bits = await subtle.deriveBits(
        { name: "PBKDF2", hash: "SHA-256", salt: decode(args.salt, "salt"), iterations: wholeNumber(args.iterations, "iterations", 1, MAX_ITERATIONS) },
        base,
        wholeNumber(args.length, "length", 16, 64) * 8,
      );
      return encode(bits);
    },
    async hkdf(args) {
      const base = await subtle.importKey("raw", decode(args.ikm, "ikm"), "HKDF", false, ["deriveBits"]);
      const bits = await subtle.deriveBits(
        { name: "HKDF", hash: "SHA-256", salt: decode(args.salt, "salt"), info: decode(args.info, "info") },
        base,
        wholeNumber(args.length, "length", 16, 64) * 8,
      );
      return encode(bits);
    },
    async seal(args) {
      const key = await subtle.importKey("raw", decode(args.key, "key"), "AES-GCM", false, ["encrypt"]);
      const sealed = await subtle.encrypt(
        { name: "AES-GCM", iv: decode(args.iv, "iv"), additionalData: decode(args.aad, "aad"), tagLength: 128 },
        key,
        decode(args.plaintext, "plaintext"),
      );
      return encode(sealed);
    },
    async open(args) {
      const key = await subtle.importKey("raw", decode(args.key, "key"), "AES-GCM", false, ["decrypt"]);
      try {
        const opened = await subtle.decrypt(
          { name: "AES-GCM", iv: decode(args.iv, "iv"), additionalData: decode(args.aad, "aad"), tagLength: 128 },
          key,
          decode(args.ciphertext, "ciphertext"),
        );
        return encode(opened);
      } catch {
        throw new Error("the envelope failed authentication");
      }
    },
    async openMany(args) {
      if (!Array.isArray(args.items) || args.items.length > MAX_OPEN_BATCH) {
        throw new Error(`items must be a list of at most ${MAX_OPEN_BATCH}`);
      }
      const key = await subtle.importKey("raw", decode(args.key, "key"), "AES-GCM", false, ["decrypt"]);
      return Promise.all(
        args.items.map(async (item) => {
          try {
            const opened = await subtle.decrypt(
              { name: "AES-GCM", iv: decode(item.iv, "iv"), additionalData: decode(item.aad, "aad"), tagLength: 128 },
              key,
              decode(item.ciphertext, "ciphertext"),
            );
            return { ok: true, data: encode(opened) };
          } catch {
            return { ok: false, error: "the envelope failed authentication" };
          }
        }),
      );
    },
    async hmac(args) {
      if (!HASHES.has(args.hash)) throw new Error("hash must be SHA-1, SHA-256 or SHA-512");
      const key = await subtle.importKey("raw", decode(args.key, "key"), { name: "HMAC", hash: args.hash }, false, ["sign"]);
      return encode(await subtle.sign("HMAC", key, decode(args.data, "data")));
    },
  };
  return async function run(op, args) {
    const handler = Object.prototype.hasOwnProperty.call(ops, op) ? ops[op] : null;
    if (!handler) throw new Error(`unknown crypto operation ${String(op)}`);
    return handler(args && typeof args === "object" ? args : {});
  };
}
