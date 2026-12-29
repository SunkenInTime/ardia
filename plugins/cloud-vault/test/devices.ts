import { VaultApi } from "../src/api.ts";
import { AuthClient } from "../src/auth.ts";
import type { CryptoBackend } from "../src/backend.ts";
import { fromBase64, toBase64Url } from "../src/bytes.ts";
import { normalizePayload } from "../src/items.ts";
import { syncNow } from "../src/sync.ts";
import { Vault } from "../src/vault.ts";
import { FakeServer } from "./fakeServer.ts";
import { backend, clock, fromFetch, memorySecrets, memoryStorage } from "./helpers.ts";

export const SERVER = "https://vault.test";
export const PASSWORD = "correct horse battery staple";

export async function device(server: FakeServer, email: string, create: boolean, time = clock(), crypto: CryptoBackend = backend) {
  const api = new VaultApi(SERVER, fromFetch(server.fetch));
  const secrets = memorySecrets();
  const storage = memoryStorage();
  const auth = new AuthClient(api, crypto, secrets);
  const signed = create ? await auth.signUp(email, PASSWORD) : await auth.signIn(email, PASSWORD);
  await auth.adopt(signed.session);
  const vault = await Vault.load(crypto, storage, signed.session.server, signed.session.userId, time.now);
  if (create) {
    await vault.create(signed.keys, signed.kdf, (wrappedKey) => api.putKey(0, wrappedKey));
  } else {
    await vault.adoptKey((await api.getKey())!, signed.keys, signed.kdf);
  }
  return { api, vault, storage, secrets, auth, time };
}

export async function reshape(vault: Vault, user: ReturnType<FakeServer["user"]>, id: string, updatedAt: number): Promise<void> {
  const current = user.items.get(id)!;
  const payload = normalizePayload("note", { title: "Reshaped", body: "now a note", updatedAt }, updatedAt);
  const sealed = await vault.seal(id, "note", payload, current.version, updatedAt);
  user.items.set(id, { ...current, kind: "note", version: sealed.version, data: sealed.data });
}

export const login = (title: string, password: string) => ({ title, username: "octo", password, urls: ["https://github.com"] });

type Held = { op: string; result: Uint8Array; release: () => void };

export function gatedBackend(base: CryptoBackend = backend) {
  const holds = new Map<string, number>();
  const held: Held[] = [];
  const waiters: (() => void)[] = [];
  const wrap =
    <A extends unknown[]>(op: string, call: (...args: A) => Promise<Uint8Array>) =>
    async (...args: A): Promise<Uint8Array> => {
      const result = await call(...args);
      const count = holds.get(op) ?? 0;
      if (count > 0) {
        holds.set(op, count - 1);
        await new Promise<void>((release) => {
          held.push({ op, result, release });
          for (const wake of waiters.splice(0)) wake();
        });
      }
      return result;
    };
  const gated: CryptoBackend = {
    random: wrap("random", base.random),
    pbkdf2: wrap("pbkdf2", base.pbkdf2),
    hkdf: wrap("hkdf", base.hkdf),
    seal: wrap("seal", base.seal),
    open: wrap("open", base.open),
    hmac: wrap("hmac", base.hmac),
  };
  return {
    backend: gated,
    hold(op: string, count = 1) {
      holds.set(op, (holds.get(op) ?? 0) + count);
    },
    async next(op: string): Promise<Held> {
      for (;;) {
        const index = held.findIndex((entry) => entry.op === op);
        if (index >= 0) return held.splice(index, 1)[0];
        await new Promise<void>((wake) => waiters.push(wake));
      }
    },
  };
}

export function holdReply(server: FakeServer, path: string) {
  let release: () => void = () => {};
  let reached: () => void = () => {};
  const arrived = new Promise<void>((done) => {
    reached = done;
  });
  const held = new Promise<void>((done) => {
    release = done;
  });
  server.beforeReply = async (seen) => {
    if (seen !== path) return;
    server.beforeReply = null;
    reached();
    await held;
  };
  return { arrived, release };
}

export function tamper(data: string): string {
  const raw = fromBase64(data);
  raw[raw.length - 1] ^= 1;
  return toBase64Url(raw);
}

export async function synced(email: string) {
  const server = new FakeServer();
  const time = clock();
  const a = await device(server, email, true, time);
  const item = await a.vault.save("login", login("Bank", "trusted"));
  await syncNow(a.vault, a.api);
  return { server, time, a, item, user: server.user(email) };
}
