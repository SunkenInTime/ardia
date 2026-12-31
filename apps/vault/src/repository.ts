export const KINDS = ["login", "card", "address", "note", "passkey"] as const;
export type Kind = (typeof KINDS)[number];

export const ITEM_ID = /^[A-Za-z0-9_-]{16,64}$/;
export const ENVELOPE = /^[A-Za-z0-9_-]+$/;
export const ENVELOPE_VERSION = 1;
export const MIN_ENVELOPE_BYTES = 1 + 12 + 16;
export const MAX_ENVELOPE_CHARS = 96 * 1024;
export const MIN_WRAPPED_KEY_CHARS = 40;
export const MAX_WRAPPED_KEY_CHARS = 512;
export const MAX_BATCH = 100;
export const MAX_PAGE = 500;
export const DEFAULT_PAGE = 200;
export const MAX_RESPONSE_BYTES = 2 * 1024 * 1024;
export const ENVELOPE_OVERHEAD_BYTES = 256;
export const STALE_OVERHEAD_BYTES = 160;
export const CONFLICT_REPLY_RESERVE_BYTES = 1024;
export const MAX_USER_ITEMS = 2_000;
export const MAX_USER_BYTES = 16 * 1024 * 1024;
export const MAX_AUDIT_EVENTS = 500;
export const SIGN_INS_PER_ACCOUNT = 10;
export const ACCOUNT_SIGN_IN_WINDOW_MS = 15 * 60_000;
export const MAX_KNOWN_ADDRESSES = 20;

export type Envelope = {
  id: string;
  kind: Kind;
  version: number;
  revision: number;
  deleted: boolean;
  data: string;
  updatedAt: string;
};

export type Change = { id: string; kind: Kind | null; expectedVersion: number; data: string; deleted: boolean };

export type Stale = Omit<Envelope, "data" | "updatedAt">;

export type Usage = { live: number; bytes: number };

export type KeyRecord = { keyVersion: number; wrappedKey: string };

export type Page = { items: Envelope[]; nextRevision: number; hasMore: boolean };

export type Conflicted = { ok: false; reason: "conflict"; conflicts: Envelope[]; stale: Stale[]; missing: string[] };

export type Applied = { ok: true; applied: Envelope[] } | Conflicted | { ok: false; reason: "quota" };

export type KeyWrite = { ok: true; keyVersion: 1 } | { ok: false; current: KeyRecord | null };

export type AuditEvent = "key.created" | "key.rotated" | "items.synced" | "device.revoked";

export type SignInCount = { attempts: number; windowStartedAt: number };

export interface SignInLedger {
  countSignIn(accountHash: string, now: number): Promise<SignInCount>;
  knowsAddress(email: string, address: string): Promise<boolean>;
  rememberSignIn(userId: string, accountHash: string, address: string | null, now: number): Promise<void>;
}

export interface VaultRepository extends SignInLedger {
  kdfForEmail(email: string): Promise<string | null>;
  reclaimUnverified(email: string, olderThan: Date): Promise<boolean>;
  getKey(userId: string): Promise<KeyRecord | null>;
  createKey(userId: string, wrappedKey: string): Promise<KeyWrite>;
  listItems(userId: string, since: number, limit: number, budget?: number): Promise<Page>;
  applyChanges(userId: string, changes: Change[]): Promise<Applied>;
  audit(userId: string, event: AuditEvent, itemCount: number): Promise<void>;
}

export class InvalidChange extends Error {
  constructor(message: string) {
    super(message);
    this.name = "InvalidChange";
  }
}

export function isKind(value: unknown): value is Kind {
  return typeof value === "string" && (KINDS as readonly string[]).includes(value);
}

function decodedLength(base64url: string): number {
  return Math.floor((base64url.length * 6) / 8);
}

export function envelopeProblem(data: string): string | null {
  if (data.length > MAX_ENVELOPE_CHARS) return "the envelope is too large";
  if (!ENVELOPE.test(data) || data.length % 4 === 1) return "the envelope must be base64url ciphertext";
  if (decodedLength(data) < MIN_ENVELOPE_BYTES) return "the envelope is too short to be ciphertext";
  const first = Buffer.from(data.slice(0, 4), "base64url")[0];
  if (first !== ENVELOPE_VERSION) return "the envelope has an unknown version";
  return null;
}

export function wrappedKeyProblem(wrappedKey: string): string | null {
  if (wrappedKey.length < MIN_WRAPPED_KEY_CHARS || wrappedKey.length > MAX_WRAPPED_KEY_CHARS) return "the wrapped key has the wrong size";
  return envelopeProblem(wrappedKey);
}

export function checkChanges(changes: Change[]): void {
  if (changes.length === 0 || changes.length > MAX_BATCH) throw new InvalidChange(`send 1 to ${MAX_BATCH} changes at a time`);
  const seen = new Set<string>();
  for (const change of changes) {
    if (!ITEM_ID.test(change.id)) throw new InvalidChange("an item id isn't valid");
    if (seen.has(change.id)) throw new InvalidChange("an item appears twice in one sync");
    seen.add(change.id);
    if (typeof change.deleted !== "boolean") throw new InvalidChange("deleted must be true or false");
    if (change.kind === null ? !change.deleted : !isKind(change.kind)) throw new InvalidChange("an item kind isn't valid");
    if (!Number.isInteger(change.expectedVersion) || change.expectedVersion < 0) throw new InvalidChange("expectedVersion must be a whole number");
    if (typeof change.data !== "string") throw new InvalidChange("every change, deletes included, carries an encrypted envelope");
    const problem = envelopeProblem(change.data);
    if (problem) throw new InvalidChange(problem);
  }
}

export function judge(changes: Change[], existing: Map<string, Envelope>): { conflicts: Envelope[]; missing: string[] } {
  const conflicts: Envelope[] = [];
  const missing: string[] = [];
  for (const change of changes) {
    const current = existing.get(change.id);
    if (!current) {
      if (change.deleted || change.expectedVersion !== 0) missing.push(change.id);
    } else if (current.version !== change.expectedVersion) {
      conflicts.push({ ...current });
    } else if (change.kind !== null && !current.deleted && current.kind !== change.kind) {
      conflicts.push({ ...current });
    }
  }
  return { conflicts, missing };
}

export function storedKind(change: Change, current: Envelope | undefined): Kind {
  if (change.deleted && current) return current.kind;
  if (change.kind === null) throw new InvalidChange("an item kind isn't valid");
  return change.kind;
}

export function overQuota(before: Usage, changes: Change[], existing: Map<string, Envelope>): boolean {
  let { live, bytes } = before;
  for (const change of changes) {
    const current = existing.get(change.id);
    bytes += change.data.length - (current?.data.length ?? 0);
    live += (change.deleted ? 0 : 1) - (current && !current.deleted ? 1 : 0);
  }
  return (live > MAX_USER_ITEMS && live > before.live) || (bytes > MAX_USER_BYTES && bytes > before.bytes);
}

export function staleOf(envelope: Envelope): Stale {
  return { id: envelope.id, kind: envelope.kind, version: envelope.version, revision: envelope.revision, deleted: envelope.deleted };
}

export function conflicted(conflicts: Envelope[], missing: string[], budget = MAX_RESPONSE_BYTES): Conflicted {
  const reserve = CONFLICT_REPLY_RESERVE_BYTES + (conflicts.length + missing.length) * STALE_OVERHEAD_BYTES;
  const kept = withinBudget(conflicts, conflicts.length, Math.max(0, budget - reserve));
  return { ok: false, reason: "conflict", conflicts: kept, stale: conflicts.slice(kept.length).map(staleOf), missing };
}

export function envelopeBytes(envelope: Pick<Envelope, "data">): number {
  return envelope.data.length + ENVELOPE_OVERHEAD_BYTES;
}

export function withinBudget<T extends Pick<Envelope, "data">>(candidates: T[], limit: number, budget: number): T[] {
  const kept: T[] = [];
  let used = 0;
  for (const candidate of candidates.slice(0, limit)) {
    used += envelopeBytes(candidate);
    if (kept.length && used > budget) break;
    kept.push(candidate);
  }
  return kept;
}

export function signInWaitSeconds(count: SignInCount, now: number): number {
  if (count.attempts <= SIGN_INS_PER_ACCOUNT) return 0;
  return Math.max(1, Math.ceil((count.windowStartedAt + ACCOUNT_SIGN_IN_WINDOW_MS - now) / 1000));
}

export function iso(value: unknown): string {
  if (value instanceof Date) return value.toISOString();
  const parsed = new Date(String(value));
  return Number.isNaN(parsed.getTime()) ? new Date(0).toISOString() : parsed.toISOString();
}
