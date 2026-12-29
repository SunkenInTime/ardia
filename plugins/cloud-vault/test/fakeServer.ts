import type { Envelope } from "../src/api.ts";

type User = {
  id: string;
  email: string;
  password: string;
  kdf: unknown;
  key: { keyVersion: number; wrappedKey: string } | null;
  items: Map<string, Envelope>;
  cursor: number;
};

type Change = { id: string; kind: string; expectedVersion: number; data: string; deleted?: boolean };

export const SERVER_MAX_BATCH = 100;
export const SERVER_MAX_BODY = 2 * 1024 * 1024;
export const SERVER_MAX_RESPONSE = 2 * 1024 * 1024;
const ENVELOPE_OVERHEAD = 256;

function envelopeBytes(envelope: Envelope): number {
  return (typeof envelope.data === "string" ? envelope.data.length : 0) + ENVELOPE_OVERHEAD;
}

function reply(status: number, body: unknown, headers: Record<string, string> = {}): Response {
  return new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json", ...headers } });
}

export class FakeServer {
  users = new Map<string, User>();
  sessions = new Map<string, string>();
  seen: { method: string; path: string; body: string; token: string }[] = [];
  offline = false;
  nextId = 1;
  batches: number[] = [];
  expired = new Set<string>();
  pulledIds: string[] = [];
  pageBytes: number[] = [];
  unverified = new Set<string>();
  resent: string[] = [];
  conflictBudget = SERVER_MAX_RESPONSE;

  beforeReply: ((path: string) => Promise<void>) | null = null;
  inflight = 0;
  peakInflight = 0;

  fetch = async (request: Request): Promise<Response> => {
    this.inflight++;
    this.peakInflight = Math.max(this.peakInflight, this.inflight);
    try {
      const response = await this.handle(request);
      const hook = this.beforeReply;
      if (hook) await hook(new URL(request.url).pathname);
      return response;
    } finally {
      this.inflight--;
    }
  };

  handle = async (request: Request): Promise<Response> => {
    if (this.offline) throw new Error("the server couldn't be reached");
    const url = new URL(request.url);
    const body = request.method === "GET" ? "" : await request.text();
    if (body.length > SERVER_MAX_BODY) return reply(413, { error: "the request is too large" });
    const token = (request.headers.get("authorization") ?? "").replace(/^Bearer /, "");
    this.seen.push({ method: request.method, path: url.pathname + url.search, body, token });
    const input = body ? JSON.parse(body) : {};
    const user = this.expired.has(token) ? undefined : this.users.get(this.sessions.get(token) ?? "");
    const path = url.pathname;
    if (path === "/api/auth/sign-up/email") {
      if (this.users.has(input.email)) return reply(422, { message: "user exists" });
      const created: User = { id: `user-${this.nextId++}`, email: input.email, password: input.password, kdf: JSON.parse(input.kdf), key: null, items: new Map(), cursor: 0 };
      this.users.set(created.email, created);
      return this.session(created);
    }
    if (path === "/api/auth/sign-in/email") {
      const found = this.users.get(input.email);
      if (!found || found.password !== input.password) return reply(401, { message: "Invalid email or password" });
      return this.session(found);
    }
    if (path === "/api/auth/send-verification-email") {
      this.resent.push(input.email);
      return reply(200, { status: true });
    }
    if (path === "/api/v1/prelogin" && request.method === "POST") {
      const found = this.users.get(String(input.email ?? "").trim().toLowerCase());
      return reply(200, { kdf: found?.kdf ?? { algorithm: "pbkdf2-sha256", iterations: 600000, salt: "ZGVjb3lkZWNveWRlY295ZA" } });
    }
    if (!user) return reply(401, { error: "sign in first" });
    if (path === "/api/v1/vault/session") return reply(200, { userId: user.id, email: user.email, sessionId: token.slice(0, 8), expiresAt: "2027-01-01T00:00:00Z" });
    if (path === "/api/auth/sign-out") {
      this.sessions.delete(token);
      return reply(200, { success: true });
    }
    if (path === "/api/v1/vault/key" && request.method === "GET") {
      return user.key ? reply(200, { ...user.key, kdf: user.kdf }) : reply(404, { error: "no key" });
    }
    if (path === "/api/v1/vault/key" && request.method === "PUT") {
      if (this.unverified.has(user.email)) return reply(403, { error: "verify your email address first; the link is in your inbox" });
      if (user.key || input.expectedKeyVersion !== 0) return reply(409, { current: user.key });
      user.key = { keyVersion: 1, wrappedKey: input.wrappedKey };
      return reply(200, { keyVersion: user.key.keyVersion });
    }
    if (path === "/api/v1/vault/items") {
      const page = this.page(user, Number(url.searchParams.get("since") ?? 0), Number(url.searchParams.get("limit") ?? 200));
      this.pulledIds.push(...page.items.map((item) => item.id));
      this.pageBytes.push(JSON.stringify(page).length);
      return reply(200, page);
    }
    if (path === "/api/v1/vault/sync") {
      if (input.changes.length > SERVER_MAX_BATCH) return reply(400, { error: "send 1 to 100 changes at a time" });
      this.batches.push(input.changes.length);
      const result = this.apply(user, input.changes as Change[]);
      if (!result.ok) return reply(409, this.conflictBody(result.conflicts, result.missing));
      const spent = result.applied.reduce((total, envelope) => total + envelopeBytes(envelope), 0);
      return reply(200, { applied: result.applied, ...this.page(user, input.since, 500, Math.max(0, SERVER_MAX_RESPONSE - spent)) });
    }
    if (path === "/api/v1/vault/devices") return reply(200, { devices: [{ id: "d1", createdAt: "", expiresAt: "", userAgent: null, current: true }] });
    return reply(404, { error: "not found" });
  };

  conflictBody(conflicts: Envelope[], missing: string[]) {
    const kept: Envelope[] = [];
    let used = 0;
    for (const conflict of conflicts) {
      used += envelopeBytes(conflict);
      if (kept.length && used > this.conflictBudget) break;
      kept.push(conflict);
    }
    const stale = conflicts.slice(kept.length).map(({ id, kind, version, revision, deleted }) => ({ id, kind, version, revision, deleted }));
    return { conflicts: kept, stale, conflictsTruncated: stale.length > 0, missing };
  }

  session(user: User): Response {
    const token = `token-${this.nextId++}`;
    this.sessions.set(token, user.email);
    return reply(200, { token, user: { id: user.id, email: user.email } }, { "set-auth-token": token });
  }

  page(user: User, since: number, limit: number, budget = SERVER_MAX_RESPONSE) {
    const all = [...user.items.values()].filter((item) => item.revision > since).sort((a, b) => a.revision - b.revision);
    const items: Envelope[] = [];
    let used = 0;
    for (const item of all.slice(0, limit)) {
      used += envelopeBytes(item);
      if (items.length && used > budget) break;
      items.push({ ...item });
    }
    return { items, nextRevision: items.length ? items[items.length - 1].revision : since, hasMore: all.length > items.length };
  }

  apply(user: User, changes: Change[]) {
    const conflicts: Envelope[] = [];
    const missing: string[] = [];
    for (const change of changes) {
      const current = user.items.get(change.id);
      if ((current?.version ?? 0) !== change.expectedVersion || (!current && change.deleted)) {
        if (current) conflicts.push({ ...current });
        else missing.push(change.id);
      } else if (current && !current.deleted && current.kind !== change.kind) {
        conflicts.push({ ...current });
      }
    }
    if (conflicts.length || missing.length) return { ok: false as const, conflicts, missing };
    const applied = changes.map((change) => {
      user.cursor += 1;
      const current = user.items.get(change.id);
      const envelope: Envelope = {
        id: change.id,
        kind: change.deleted && current ? current.kind : change.kind,
        version: change.expectedVersion + 1,
        revision: user.cursor,
        deleted: change.deleted === true,
        data: change.data,
        updatedAt: new Date(Date.parse("2026-12-07T12:00:00Z") + user.cursor * 1000).toISOString(),
      };
      user.items.set(change.id, envelope);
      return { ...envelope };
    });
    return { ok: true as const, applied };
  }

  expireSessions(): void {
    for (const token of this.sessions.keys()) this.expired.add(token);
  }

  user(email: string): User {
    return this.users.get(email) as User;
  }
}
