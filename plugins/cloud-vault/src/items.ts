import type { Kind } from "../../../apps/vault/src/repository.ts";
import { parseOrigin } from "./matching.ts";
import type { MatchMode } from "./matching.ts";
import { parseTotp } from "./totp.ts";

export type { Kind };
export const KINDS: readonly Kind[] = ["login", "card", "address", "note", "passkey"];

export type Login = {
  title: string;
  username: string;
  password: string;
  urls: string[];
  match?: MatchMode;
  totp?: string;
  notes?: string;
  lastUsedAt?: number;
  updatedAt: number;
};
export type Card = { title: string; holder: string; number: string; expiry: string; code: string; notes?: string; updatedAt: number };
export type Address = {
  title: string;
  name: string;
  line1: string;
  line2?: string;
  city: string;
  region: string;
  postcode: string;
  country: string;
  email?: string;
  phone?: string;
  updatedAt: number;
};
export type Note = { title: string; body: string; updatedAt: number };
export type Passkey = { title: string; rpId: string; userName: string; credentialId: string; updatedAt: number };

export type Payload = Login | Card | Address | Note | Passkey;

export type VaultItem = { id: string; kind: Kind; version: number; revision: number; data: Payload };

export type Summary = { id: string; kind: Kind; title: string; subtitle: string; hasTotp: boolean; urls: string[] };

const MAX_TEXT = 4096;
const MAX_URLS = 16;
const ID_PATTERN = /^[A-Za-z0-9_-]{16,64}$/;

type Fields = Record<string, unknown>;

export function isKind(value: unknown): value is Kind {
  return typeof value === "string" && (KINDS as readonly string[]).includes(value);
}

export function validId(id: unknown): id is string {
  return typeof id === "string" && ID_PATTERN.test(id);
}

function text(fields: Fields, key: string, required: boolean, max = MAX_TEXT): string | undefined {
  const value = fields[key];
  if (value === undefined || value === null || value === "") {
    if (required) throw new Error(`${key} is required`);
    return undefined;
  }
  if (typeof value !== "string" || value.length > max) throw new Error(`${key} must be text of at most ${max} characters`);
  return value;
}

function stamp(fields: Fields, now: number): number {
  const value = fields.updatedAt;
  return typeof value === "number" && Number.isFinite(value) && value > 0 ? value : now;
}

function urlsOf(fields: Fields): string[] {
  const raw = fields.urls;
  if (raw === undefined) return [];
  if (!Array.isArray(raw) || raw.length > MAX_URLS) throw new Error(`urls must be a list of at most ${MAX_URLS}`);
  return raw.map((url) => {
    if (typeof url !== "string" || !parseOrigin(url)) throw new Error("each url must be an http or https address");
    return url.trim();
  });
}

function optional<T extends object>(base: T, extra: Record<string, unknown>): T {
  for (const [key, value] of Object.entries(extra)) if (value !== undefined) (base as Record<string, unknown>)[key] = value;
  return base;
}

export function normalizePayload(kind: Kind, value: unknown, now: number): Payload {
  if (!value || typeof value !== "object" || Array.isArray(value)) throw new Error("an item must be an object");
  const fields = value as Fields;
  const title = text(fields, "title", true, 200) as string;
  const updatedAt = stamp(fields, now);
  if (kind === "login") {
    const totp = text(fields, "totp", false, 2048);
    if (totp) parseTotp(totp, true);
    const match = fields.match === "site" ? "site" : undefined;
    const lastUsedAt = typeof fields.lastUsedAt === "number" ? fields.lastUsedAt : undefined;
    const login: Login = { title, username: text(fields, "username", false) ?? "", password: text(fields, "password", false) ?? "", urls: urlsOf(fields), updatedAt };
    return optional(login, { match, totp, notes: text(fields, "notes", false), lastUsedAt });
  }
  if (kind === "card") {
    const number = (text(fields, "number", true, 32) as string).replace(/[\s-]/g, "");
    if (!/^\d{12,19}$/.test(number)) throw new Error("the card number must be 12 to 19 digits");
    const expiry = text(fields, "expiry", true, 7) as string;
    if (!/^(0[1-9]|1[0-2])\/\d{2}(\d{2})?$/.test(expiry)) throw new Error("expiry must look like MM/YY");
    const card: Card = { title, holder: text(fields, "holder", false, 200) ?? "", number, expiry, code: text(fields, "code", false, 4) ?? "", updatedAt };
    return optional(card, { notes: text(fields, "notes", false) });
  }
  if (kind === "address") {
    const address: Address = {
      title,
      name: text(fields, "name", false, 200) ?? "",
      line1: text(fields, "line1", false, 200) ?? "",
      city: text(fields, "city", false, 200) ?? "",
      region: text(fields, "region", false, 200) ?? "",
      postcode: text(fields, "postcode", false, 32) ?? "",
      country: text(fields, "country", false, 64) ?? "",
      updatedAt,
    };
    return optional(address, { line2: text(fields, "line2", false, 200), email: text(fields, "email", false, 320), phone: text(fields, "phone", false, 64) });
  }
  if (kind === "note") return { title, body: text(fields, "body", false, 32 * 1024) ?? "", updatedAt };
  return {
    title,
    rpId: text(fields, "rpId", true, 253) as string,
    userName: text(fields, "userName", false, 256) ?? "",
    credentialId: text(fields, "credentialId", true, 1024) as string,
    updatedAt,
  };
}

function masked(number: string): string {
  return `•••• ${number.slice(-4)}`;
}

export function summarize(item: VaultItem): Summary {
  const base = { id: item.id, kind: item.kind, title: item.data.title, hasTotp: false, urls: [] as string[] };
  if (item.kind === "login") {
    const login = item.data as Login;
    return { ...base, subtitle: login.username, hasTotp: Boolean(login.totp), urls: login.urls };
  }
  if (item.kind === "card") return { ...base, subtitle: masked((item.data as Card).number) };
  if (item.kind === "address") return { ...base, subtitle: (item.data as Address).city };
  if (item.kind === "passkey") return { ...base, subtitle: (item.data as Passkey).rpId };
  return { ...base, subtitle: "" };
}

export function search(items: VaultItem[], query: string): Summary[] {
  const needle = query.trim().toLowerCase();
  const summaries = items.map(summarize);
  const hits = needle
    ? summaries.filter((summary) =>
        [summary.title, summary.subtitle, ...summary.urls].some((field) => field.toLowerCase().includes(needle)),
      )
    : summaries;
  return hits.sort((a, b) => a.title.localeCompare(b.title));
}
