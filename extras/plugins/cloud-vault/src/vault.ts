import type { Envelope, KeyRecord } from "./api.ts";
import type { CryptoBackend } from "./backend.ts";
import { toBase64Url, wipe } from "./bytes.ts";
import { OPEN_BATCH_SIZE, VaultCryptoError, deriveAccountKeys, isTombstone, newVaultKey, openItem, openItemsBatch, sealItem, sealTombstone, unwrapVaultKey, wrapVaultKey } from "./crypto.ts";
import type { AccountKeys } from "./crypto.ts";
import { isKind, normalizePayload, validId } from "./items.ts";
import type { Kind, Login, Payload, VaultItem } from "./items.ts";

export const STATE_KEY = "vault";
export const HOST_STORAGE_BYTES = 4 * 1024 * 1024;
export const STORAGE_HEADROOM_BYTES = 64 * 1024;
export const VAULT_STORAGE_BUDGET = HOST_STORAGE_BYTES - STORAGE_HEADROOM_BYTES;
export const LAST_USED_EVERY_MS = 24 * 60 * 60 * 1000;

export type Pending = { id: string; kind: Kind; baseVersion: number; version: number; data: string; deleted: boolean; updatedAt: number };

export type LocalState = {
  server: string;
  userId: string;
  cursor: number;
  key: KeyRecord | null;
  envelopes: Record<string, Envelope>;
  pending: Record<string, Pending>;
};

export type Txn = { state: LocalState; after: (() => void)[] };

export type Storage = { get(key: string): Promise<unknown>; set(key: string, value: unknown): Promise<void> };

export class RollbackError extends Error {
  itemId: string;

  constructor(itemId: string) {
    super("the server sent an older copy of an item than this device has already seen");
    this.name = "RollbackError";
    this.itemId = itemId;
  }
}

export class LockedError extends Error {
  constructor(message = "Cloud Vault locked before that finished") {
    super(message);
    this.name = "LockedError";
  }
}

export class StorageError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "StorageError";
  }
}

export function emptyState(server: string, userId: string): LocalState {
  return { server, userId, cursor: 0, key: null, envelopes: {}, pending: {} };
}

function pendingOf(value: unknown): Pending | null {
  if (!value || typeof value !== "object") return null;
  const fields = value as Record<string, unknown>;
  if (!validId(fields.id) || !isKind(fields.kind) || typeof fields.data !== "string") return null;
  if (!Number.isInteger(fields.baseVersion) || !Number.isInteger(fields.version) || typeof fields.updatedAt !== "number") return null;
  return { id: fields.id, kind: fields.kind, baseVersion: fields.baseVersion as number, version: fields.version as number, data: fields.data, deleted: fields.deleted === true, updatedAt: fields.updatedAt };
}

function validState(value: unknown, server: string, userId: string): LocalState | null {
  if (!value || typeof value !== "object") return null;
  const state = value as LocalState;
  if (state.server !== server || state.userId !== userId || !Number.isSafeInteger(state.cursor) || state.cursor < 0) return null;
  if (!state.envelopes || typeof state.envelopes !== "object" || !state.pending || typeof state.pending !== "object") return null;
  const pending: Record<string, Pending> = {};
  for (const [id, raw] of Object.entries(state.pending)) {
    const entry = pendingOf(raw);
    if (entry && entry.id === id) pending[id] = entry;
  }
  return { ...state, pending };
}

function copyOf(state: LocalState): { copy: LocalState; text: string } {
  const text = JSON.stringify(state);
  return { copy: JSON.parse(text) as LocalState, text };
}

export class Vault {
  backend: CryptoBackend;
  storage: Storage;
  state: LocalState;
  vaultKey: Uint8Array | null = null;
  items = new Map<string, VaultItem>();
  damaged = new Set<string>();
  rejected = new Set<string>();
  rejections = 0;
  lockGeneration = 0;
  now: () => number;
  private queue: Promise<unknown> = Promise.resolve();

  constructor(backend: CryptoBackend, storage: Storage, state: LocalState, now: () => number = Date.now) {
    this.backend = backend;
    this.storage = storage;
    this.state = state;
    this.now = now;
  }

  static async load(backend: CryptoBackend, storage: Storage, server: string, userId: string, now?: () => number): Promise<Vault> {
    const stored = validState(await storage.get(STATE_KEY), server, userId);
    return new Vault(backend, storage, stored ?? emptyState(server, userId), now);
  }

  get unlocked(): boolean {
    return this.vaultKey !== null;
  }

  exclusive<T>(work: () => Promise<T>): Promise<T> {
    const next = this.queue.then(work);
    this.queue = next.catch(() => {});
    return next;
  }

  async commit(next: LocalState, before = JSON.stringify(this.state)): Promise<void> {
    const { copy, text } = copyOf(next);
    if (text === before) return;
    if (text.length > VAULT_STORAGE_BUDGET && text.length > before.length) {
      throw new StorageError(`Cloud Vault couldn't save that change: this Mac's copy of the vault would pass the ${HOST_STORAGE_BYTES / 1024 / 1024} MiB plugin storage limit. Delete some items and try again.`);
    }
    try {
      await this.storage.set(STATE_KEY, copy);
    } catch (error) {
      const reason = error instanceof Error ? error.message : String(error);
      throw new StorageError(`Cloud Vault couldn't save that change to this Mac (${reason.slice(0, 120)}), so nothing changed. Free some space and try again.`);
    }
    this.state = copy;
  }

  transact<T>(work: (txn: Txn) => Promise<T>): Promise<T> {
    return this.exclusive(async () => {
      const { copy, text } = copyOf(this.state);
      const txn: Txn = { state: copy, after: [] };
      const result = await work(txn);
      await this.commit(txn.state, text);
      for (const effect of txn.after) effect();
      return result;
    });
  }

  private install(vaultKey: Uint8Array, generation: number): void {
    if (generation !== this.lockGeneration) {
      wipe(vaultKey);
      throw new LockedError();
    }
    if (this.vaultKey !== vaultKey) wipe(this.vaultKey);
    this.vaultKey = vaultKey;
  }

  async create(keys: AccountKeys, kdf: KeyRecord["kdf"], upload: (wrappedKey: string) => Promise<number>): Promise<KeyRecord> {
    const generation = this.lockGeneration;
    let vaultKey: Uint8Array | null = null;
    let record: KeyRecord;
    try {
      vaultKey = await newVaultKey(this.backend);
      const wrappedKey = await wrapVaultKey(this.backend, keys.wrapKey, vaultKey, this.state.userId, 1);
      this.still(generation);
      record = { keyVersion: await upload(wrappedKey), wrappedKey, kdf };
      await this.transact(async (txn) => {
        txn.state.key = record;
      });
    } catch (error) {
      wipe(vaultKey);
      throw error;
    } finally {
      wipe(keys.authKey, keys.wrapKey);
    }
    this.install(vaultKey, generation);
    return record;
  }

  async adoptKey(record: KeyRecord, keys: AccountKeys, kdf: KeyRecord["kdf"]): Promise<void> {
    const generation = this.lockGeneration;
    let vaultKey: Uint8Array | null = null;
    try {
      vaultKey = await unwrapVaultKey(this.backend, keys.wrapKey, record.wrappedKey, this.state.userId, record.keyVersion);
      this.still(generation);
      await this.transact(async (txn) => {
        txn.state.key = { keyVersion: record.keyVersion, wrappedKey: record.wrappedKey, kdf };
      });
    } catch (error) {
      wipe(vaultKey);
      throw error;
    } finally {
      wipe(keys.authKey, keys.wrapKey);
    }
    this.install(vaultKey, generation);
    await this.decryptAll();
  }

  async unlock(password: string): Promise<void> {
    const record = this.state.key;
    if (!record) throw new Error("this device has no vault key yet; sign in again");
    const generation = this.lockGeneration;
    const keys = await deriveAccountKeys(this.backend, password, record.kdf);
    if (generation !== this.lockGeneration) {
      wipe(keys.authKey, keys.wrapKey);
      throw new LockedError();
    }
    await this.unlockWith(keys);
  }

  async unlockWith(keys: AccountKeys): Promise<void> {
    const record = this.state.key;
    const generation = this.lockGeneration;
    let vaultKey: Uint8Array;
    try {
      if (!record) throw new Error("this device has no vault key yet; sign in again");
      vaultKey = await unwrapVaultKey(this.backend, keys.wrapKey, record.wrappedKey, this.state.userId, record.keyVersion);
    } catch (error) {
      if (error instanceof VaultCryptoError && error.code === "tampered" && generation === this.lockGeneration) throw new Error("the master password is wrong");
      if (generation !== this.lockGeneration) throw new LockedError();
      throw error;
    } finally {
      wipe(keys.authKey, keys.wrapKey);
    }
    this.install(vaultKey, generation);
    await this.decryptAll();
  }

  lock(): void {
    this.lockGeneration++;
    wipe(this.vaultKey);
    this.vaultKey = null;
    this.items.clear();
    this.damaged.clear();
    this.rejected.clear();
  }

  private key(): Uint8Array {
    if (!this.vaultKey) throw new LockedError("the vault is locked");
    return this.vaultKey;
  }

  still(generation: number): void {
    if (generation !== this.lockGeneration) throw new LockedError();
  }

  async open(id: string, kind: string, version: number, data: string, deleted = false): Promise<Payload | null> {
    if (!isKind(kind)) throw new VaultCryptoError("format", "the item has an unknown kind");
    const key = this.key();
    const generation = this.lockGeneration;
    let payload: unknown;
    try {
      payload = await openItem(this.backend, key, { userId: this.state.userId, itemId: id, version, kind }, data);
    } catch (error) {
      this.still(generation);
      throw error;
    }
    this.still(generation);
    if (isTombstone(payload) !== deleted) throw new VaultCryptoError("tampered", "the server changed whether an item is deleted");
    return deleted ? null : normalizePayload(kind, payload, this.now());
  }

  openPending(pending: Pending): Promise<Payload | null> {
    return this.open(pending.id, pending.kind, pending.version, pending.data, pending.deleted);
  }

  async decryptAll(): Promise<void> {
    const generation = this.lockGeneration;
    this.items.clear();
    this.damaged.clear();
    const active: Envelope[] = [];
    for (const envelope of Object.values(this.state.envelopes)) {
      if (!this.unlocked || this.state.pending[envelope.id]) continue;
      if (envelope.deleted) this.show(envelope, null);
      else if (!isKind(envelope.kind)) this.damaged.add(envelope.id);
      else active.push(envelope);
    }
    if (active.length > 0) {
      const key = this.key();
      for (let i = 0; i < active.length; ) {
        this.still(generation);
        const chunk: Envelope[] = [];
        let bytes = 0;
        while (i < active.length && chunk.length < OPEN_BATCH_SIZE) {
          const size = active[i].data.length + 256;
          if (chunk.length > 0 && bytes + size > 512 * 1024) break;
          chunk.push(active[i++]);
          bytes += size;
        }
        const opened = await openItemsBatch(this.backend, key, chunk.map((e) => ({ header: { userId: this.state.userId, itemId: e.id, version: e.version, kind: e.kind }, envelope: e.data })));
        this.still(generation);
        for (let j = 0; j < chunk.length; j++) {
          const e = chunk[j];
          const res = opened[j];
          try {
            if (!res.ok || isTombstone(res.value)) throw new VaultCryptoError("tampered", "invalid");
            this.show(e, normalizePayload(e.kind as Kind, res.value, this.now()));
          } catch {
            this.items.delete(e.id);
            this.damaged.add(e.id);
          }
        }
      }
    }
    for (const pending of Object.values(this.state.pending)) await this.decryptPending(pending);
    this.still(generation);
  }

  show(envelope: Envelope, data: Payload | null): void {
    if (!this.unlocked) return;
    this.damaged.delete(envelope.id);
    if (envelope.deleted || !data) this.items.delete(envelope.id);
    else this.items.set(envelope.id, { id: envelope.id, kind: envelope.kind as Kind, version: envelope.version, revision: envelope.revision, data });
  }

  showPending(pending: Pending, data: Payload | null): void {
    if (!this.unlocked) return;
    if (pending.deleted || !data) this.items.delete(pending.id);
    else this.items.set(pending.id, { id: pending.id, kind: pending.kind, version: pending.version, revision: 0, data });
  }

  async decryptEnvelope(envelope: Envelope): Promise<void> {
    if (!this.unlocked || this.state.pending[envelope.id]) return;
    if (envelope.deleted) {
      this.show(envelope, null);
      return;
    }
    try {
      this.show(envelope, await this.open(envelope.id, envelope.kind, envelope.version, envelope.data));
    } catch (error) {
      if (error instanceof LockedError) throw error;
      this.items.delete(envelope.id);
      this.damaged.add(envelope.id);
    }
  }

  async decryptPending(pending: Pending): Promise<void> {
    if (!this.unlocked) return;
    this.showPending(pending, pending.deleted ? null : await this.openPending(pending));
  }

  async newId(): Promise<string> {
    return toBase64Url(await this.backend.random(18));
  }

  async seal(id: string, kind: Kind, payload: Payload | null, baseVersion: number, updatedAt: number): Promise<Pending> {
    if (!Number.isSafeInteger(baseVersion) || baseVersion < 0) throw new Error("the item's version isn't valid");
    const version = baseVersion + 1;
    const key = this.key();
    const generation = this.lockGeneration;
    const header = { userId: this.state.userId, itemId: id, version, kind };
    const data = payload ? await sealItem(this.backend, key, header, payload) : await sealTombstone(this.backend, key, header, updatedAt);
    this.still(generation);
    return { id, kind, baseVersion, version, data, deleted: !payload, updatedAt };
  }

  save(kind: Kind, raw: unknown, existingId?: string, edited = true): Promise<VaultItem> {
    return this.transact(async (txn) => {
      const id = existingId ?? (await this.newId());
      if (!validId(id)) throw new Error("the item id isn't valid");
      const current = txn.state.envelopes[id];
      if (current && !current.deleted && current.kind !== kind) throw new Error("an item can't change its kind");
      const stamped = edited ? { ...(raw as Record<string, unknown>), updatedAt: this.now() } : raw;
      const payload = normalizePayload(kind, stamped, this.now());
      const base = txn.state.pending[id]?.baseVersion ?? current?.version ?? 0;
      const pending = await this.seal(id, kind, payload, base, payload.updatedAt);
      txn.state.pending[id] = pending;
      txn.after.push(() => this.showPending(pending, payload));
      return { id, kind, version: pending.version, revision: 0, data: payload };
    });
  }

  remove(id: string): Promise<void> {
    return this.transact(async (txn) => {
      const current = txn.state.envelopes[id];
      const pending = txn.state.pending[id];
      const kind = pending?.kind ?? (isKind(current?.kind) ? current.kind : undefined);
      if (!kind) return;
      if (pending?.deleted) {
        txn.after.push(() => this.items.delete(id));
        return;
      }
      if (current?.deleted) {
        delete txn.state.pending[id];
      } else {
        const base = pending?.baseVersion ?? current?.version ?? 0;
        txn.state.pending[id] = await this.seal(id, kind, null, base, this.now());
        if (current) txn.state.envelopes[id] = { ...current, deleted: true, data: "" };
      }
      txn.after.push(() => this.items.delete(id));
    });
  }

  touchLastUsed(id: string, at: number): Promise<boolean> {
    const cached = this.items.get(id);
    const lastUsedAt = cached?.kind === "login" ? (cached.data as Login).lastUsedAt : undefined;
    if (!cached || cached.kind !== "login" || (lastUsedAt && at - lastUsedAt < LAST_USED_EVERY_MS)) return Promise.resolve(false);
    return this.transact(async (txn) => {
      const pending = txn.state.pending[id];
      const current = txn.state.envelopes[id];
      const source = pending ?? current;
      if (!this.unlocked || !source || source.deleted || source.kind !== "login") return false;
      const opened = pending ? await this.openPending(pending) : current ? await this.open(current.id, current.kind, current.version, current.data) : null;
      const login = opened as Login | null;
      if (!login || (login.lastUsedAt && at - login.lastUsedAt < LAST_USED_EVERY_MS)) return false;
      const payload = normalizePayload("login", { ...login, lastUsedAt: at }, this.now());
      const next = await this.seal(id, "login", payload, pending?.baseVersion ?? current?.version ?? 0, payload.updatedAt);
      txn.state.pending[id] = next;
      txn.after.push(() => this.showPending(next, payload));
      return true;
    });
  }

  list(): VaultItem[] {
    return [...this.items.values()];
  }
}

export function checkRollback(state: LocalState, envelope: Envelope): "new" | "same" {
  const known = state.envelopes[envelope.id];
  if (!known || envelope.version > known.version) return "new";
  if (envelope.version === known.version && known.deleted && known.data === "") return "same";
  if (envelope.version === known.version && envelope.data === known.data && envelope.deleted === known.deleted) return "same";
  throw new RollbackError(envelope.id);
}
