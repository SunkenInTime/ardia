import type { Envelope, Page, Stale } from "../../../apps/vault/src/repository.ts";
import type { KdfParams } from "./crypto.ts";
import { isLoopback, parseOrigin } from "./matching.ts";

export type { Envelope, Page, Stale };

export type HttpRequest = { method: string; headers: Record<string, string>; body?: string; timeoutMs?: number };
export type HttpResponse = { status: number; headers: Record<string, string>; body: string };
export type Http = (url: string, init: HttpRequest) => Promise<HttpResponse>;

export type KeyRecord = { keyVersion: number; wrappedKey: string; kdf: KdfParams };
export type Change = { id: string; kind: string; expectedVersion: number; data: string; deleted: boolean };
export type SyncResult = Page & { applied: Envelope[] };
export type SessionInfo = { userId: string; email: string; sessionId: string; expiresAt: string };
export type Device = { id: string; createdAt: string; expiresAt: string; userAgent: string | null; current: boolean };
export type Signed = { token: string; userId: string; email: string };

export const REQUEST_TIMEOUT_MS = 30_000;

export class ApiError extends Error {
  status: number;
  body: unknown;

  constructor(status: number, message: string, body: unknown) {
    super(message);
    this.name = "ApiError";
    this.status = status;
    this.body = body;
  }
}

export class ConflictError extends ApiError {
  conflicts: Envelope[];
  missing: string[];
  stale: Stale[];
  truncated: boolean;

  constructor(body: unknown) {
    super(409, "the vault changed on another device", body);
    this.name = "ConflictError";
    const fields = (body ?? {}) as { current?: Envelope; conflicts?: Envelope[]; missing?: unknown; stale?: unknown; conflictsTruncated?: unknown };
    this.conflicts = Array.isArray(fields.conflicts) ? fields.conflicts : fields.current ? [fields.current] : [];
    this.missing = Array.isArray(fields.missing) ? fields.missing.filter((id): id is string => typeof id === "string") : [];
    this.stale = Array.isArray(fields.stale) ? fields.stale.filter((entry): entry is Stale => !!entry && typeof entry === "object" && typeof entry.id === "string") : [];
    this.truncated = fields.conflictsTruncated === true || this.stale.length > 0;
  }
}

export function checkedServer(raw: string): string {
  const origin = parseOrigin(raw);
  if (!origin) throw new Error("the server must be an http or https address");
  if (origin.scheme !== "https" && !isLoopback(origin.host)) throw new Error("the server must use https");
  return origin.origin;
}

function parsed(body: string): unknown {
  if (!body) return null;
  try {
    return JSON.parse(body);
  } catch {
    return null;
  }
}

function waitText(retryAfter: string | undefined): string {
  const seconds = Number(retryAfter);
  return seconds > 60 ? `${Math.ceil(seconds / 60)} minutes` : "a minute";
}

function messageOf(status: number, body: unknown, headers: Record<string, string>): string {
  const fields = (body ?? {}) as { message?: unknown; error?: unknown };
  const said = typeof fields.message === "string" ? fields.message : typeof fields.error === "string" ? fields.error : "";
  if (status === 401) return "your session ended; sign in again";
  if (status === 429) return `too many requests; try again in ${waitText(headers["retry-after"])}`;
  return said ? said.slice(0, 200) : `the vault server answered ${status}`;
}

export class VaultApi {
  server: string;
  http: Http;
  token: string | null;

  constructor(server: string, http: Http, token: string | null = null) {
    this.server = checkedServer(server);
    this.http = http;
    this.token = token;
  }

  as(token: string | null, http: Http = this.http): VaultApi {
    return new VaultApi(this.server, http, token);
  }

  async request(method: string, path: string, body?: unknown): Promise<{ body: unknown; headers: Record<string, string> }> {
    const headers: Record<string, string> = { accept: "application/json" };
    if (body !== undefined) headers["content-type"] = "application/json";
    if (this.token) headers.authorization = `Bearer ${this.token}`;
    const init: HttpRequest = { method, headers, timeoutMs: REQUEST_TIMEOUT_MS };
    if (body !== undefined) init.body = JSON.stringify(body);
    const response = await this.http(`${this.server}${path}`, init);
    const answer = parsed(response.body);
    if (response.status === 409) throw new ConflictError(answer);
    if (response.status < 200 || response.status >= 300) throw new ApiError(response.status, messageOf(response.status, answer, response.headers), answer);
    return { body: answer, headers: response.headers };
  }

  async prelogin(email: string): Promise<KdfParams> {
    const { body } = await this.request("POST", "/api/v1/prelogin", { email });
    return (body as { kdf: KdfParams }).kdf;
  }

  private signed(answer: { body: unknown; headers: Record<string, string> }): Signed {
    const body = (answer.body ?? {}) as { token?: string; user?: { id?: string; email?: string } };
    const token = answer.headers["set-auth-token"] || body.token;
    if (!token || !body.user?.id) throw new ApiError(500, "the server didn't return a session", body);
    return { token, userId: body.user.id, email: body.user.email ?? "" };
  }

  async signUp(email: string, password: string, kdf: KdfParams): Promise<Signed> {
    return this.signed(await this.request("POST", "/api/auth/sign-up/email", { email, password, name: email, kdf: JSON.stringify(kdf) }));
  }

  async signIn(email: string, password: string): Promise<Signed> {
    return this.signed(await this.request("POST", "/api/auth/sign-in/email", { email, password }));
  }

  async session(): Promise<SessionInfo | null> {
    const { body } = await this.request("GET", "/api/v1/vault/session");
    const found = (body ?? {}) as Partial<SessionInfo>;
    if (typeof found.userId !== "string" || typeof found.email !== "string") return null;
    return { userId: found.userId, email: found.email, sessionId: String(found.sessionId ?? ""), expiresAt: String(found.expiresAt ?? "") };
  }

  async signOut(): Promise<void> {
    try {
      await this.request("POST", "/api/auth/sign-out", {});
    } finally {
      this.token = null;
    }
  }

  async getKey(): Promise<KeyRecord | null> {
    try {
      return (await this.request("GET", "/api/v1/vault/key")).body as KeyRecord;
    } catch (error) {
      if (error instanceof ApiError && error.status === 404) return null;
      throw error;
    }
  }

  async putKey(expectedKeyVersion: number, wrappedKey: string): Promise<number> {
    const { body } = await this.request("PUT", "/api/v1/vault/key", { expectedKeyVersion, wrappedKey });
    return (body as { keyVersion: number }).keyVersion;
  }

  async pull(since: number, limit = 200): Promise<Page> {
    return (await this.request("GET", `/api/v1/vault/items?since=${since}&limit=${limit}`)).body as Page;
  }

  async putItem(id: string, kind: string, expectedVersion: number, data: string): Promise<Envelope> {
    const { body } = await this.request("PUT", `/api/v1/vault/items/${encodeURIComponent(id)}`, { kind, expectedVersion, data });
    return (body as { item: Envelope }).item;
  }

  async deleteItem(id: string, version: number, tombstone: string): Promise<Envelope> {
    const { body } = await this.request("DELETE", `/api/v1/vault/items/${encodeURIComponent(id)}`, { version, data: tombstone });
    return (body as { item: Envelope }).item;
  }

  async resendVerification(email: string): Promise<void> {
    await this.request("POST", "/api/auth/send-verification-email", { email });
  }

  async sync(since: number, changes: Change[]): Promise<SyncResult> {
    return (await this.request("POST", "/api/v1/vault/sync", { since, changes })).body as SyncResult;
  }

  async devices(): Promise<Device[]> {
    return ((await this.request("GET", "/api/v1/vault/devices")).body as { devices: Device[] }).devices;
  }

  async revokeDevice(id: string): Promise<void> {
    await this.request("DELETE", `/api/v1/vault/devices/${encodeURIComponent(id)}`);
  }
}
