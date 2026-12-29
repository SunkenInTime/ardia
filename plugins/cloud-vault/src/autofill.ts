import type { Login, VaultItem } from "./items.ts";
import { fillable, parseOrigin, rankMatches, sameOrigin } from "./matching.ts";

export const MAX_CAPTURES = 3;
export const MAX_FIELD = 4096;

export type Sender = { url: string; frameId: number; tabActive: boolean };

export type Filled = { ok: true; username: string; password: string; totp: string | null };

export type Candidate = { id: string; title: string; username: string; tier: string };

export type Captured = { origin: string; url: string; username: string; password: string; at: number; updates: string | null };

export type Denied = { ok: false; reason: string };

export type AutofillDeps = {
  unlocked(): boolean;
  activeUrl(): string | null;
  logins(): VaultItem[];
  totp(item: VaultItem): Promise<string | null>;
  markUsed(id: string): Promise<void>;
  epoch(): number;
  now(): number;
};

function deny(reason: string): Denied {
  return { ok: false, reason };
}

export function senderOf(raw: unknown): Sender | null {
  if (!raw || typeof raw !== "object") return null;
  const fields = raw as Record<string, unknown>;
  if (typeof fields.url !== "string" || fields.url.length > 8192) return null;
  if (typeof fields.frameId !== "number" || typeof fields.tabActive !== "boolean") return null;
  return { url: fields.url, frameId: fields.frameId, tabActive: fields.tabActive };
}

export function checkSender(sender: Sender | null, activeUrl: string | null): { ok: true; origin: string } | Denied {
  if (!sender) return deny("the request didn't say where it came from");
  if (sender.frameId !== 0) return deny("Cloud Vault only fills the page itself, not frames inside it");
  if (!sender.tabActive) return deny("Cloud Vault only fills the tab you're looking at");
  const origin = parseOrigin(sender.url);
  if (!origin || !fillable(origin)) return deny("Cloud Vault only fills https pages");
  if (!activeUrl || !sameOrigin(activeUrl, sender.url)) return deny("the page isn't the active tab");
  return { ok: true, origin: origin.origin };
}

function text(value: unknown): string {
  return typeof value === "string" ? value.slice(0, MAX_FIELD) : "";
}

export class AutofillBroker {
  deps: AutofillDeps;
  captures: Captured[] = [];

  constructor(deps: AutofillDeps) {
    this.deps = deps;
  }

  private ready(sender: Sender | null): { ok: true; origin: string } | Denied {
    if (!this.deps.unlocked()) return deny("Cloud Vault is locked");
    return checkSender(sender, this.deps.activeUrl());
  }

  matches(url: string): { item: VaultItem; tier: string }[] {
    const logins = this.deps.logins().filter((item) => item.kind === "login");
    const matchable = logins.map((item) => {
      const login = item.data as Login;
      return { id: item.id, urls: login.urls, match: login.match, lastUsedAt: login.lastUsedAt, item };
    });
    return rankMatches(matchable, url).map((ranked) => ({ item: ranked.item.item, tier: ranked.tier }));
  }

  query(rawSender: unknown): { ok: true; candidates: Candidate[] } | Denied {
    const sender = senderOf(rawSender);
    const checked = this.ready(sender);
    if (!checked.ok) return checked;
    const candidates = this.matches((sender as Sender).url).map(({ item, tier }) => {
      const login = item.data as Login;
      return { id: item.id, title: login.title, username: login.username, tier };
    });
    return { ok: true, candidates };
  }

  private stillFor(sender: Sender, epoch: number): Denied | null {
    if (this.deps.epoch() !== epoch) return deny("Cloud Vault locked before the fill finished");
    const checked = this.ready(sender);
    return checked.ok ? null : checked;
  }

  async fill(rawSender: unknown, itemId: unknown): Promise<Filled | Denied> {
    const epoch = this.deps.epoch();
    const sender = senderOf(rawSender);
    const checked = this.ready(sender);
    if (!checked.ok || !sender) return checked.ok ? deny("the request didn't say where it came from") : checked;
    const found = this.matches(sender.url).find(({ item }) => item.id === itemId);
    if (!found) return deny("that login isn't saved for this site");
    const login = found.item.data as Login;
    const totp = login.totp ? await this.deps.totp(found.item) : null;
    const moved = this.stillFor(sender, epoch);
    if (moved) return moved;
    await this.deps.markUsed(found.item.id).catch(() => {});
    return this.stillFor(sender, epoch) ?? { ok: true, username: login.username, password: login.password, totp };
  }

  capture(rawSender: unknown, rawUsername: unknown, rawPassword: unknown): { ok: true; saved: "new" | "update" | "known" } | Denied {
    const sender = senderOf(rawSender);
    const checked = this.ready(sender);
    if (!checked.ok) return checked;
    const username = text(rawUsername).trim();
    const password = text(rawPassword);
    if (!password) return deny("there's no password to save");
    const existing = this.matches((sender as Sender).url)
      .map(({ item }) => item)
      .filter((item) => item.kind === "login" && (item.data as Login).username === username);
    if (existing.some((item) => (item.data as Login).password === password)) return { ok: true, saved: "known" };
    const updates = existing[0]?.id ?? null;
    const capture: Captured = { origin: checked.origin, url: (sender as Sender).url, username, password, at: this.deps.now(), updates };
    this.captures = [capture, ...this.captures.filter((known) => known.origin !== capture.origin || known.username !== username)].slice(0, MAX_CAPTURES);
    return { ok: true, saved: updates ? "update" : "new" };
  }

  takeCapture(origin: string, username: string): Captured | null {
    const found = this.captures.find((capture) => capture.origin === origin && capture.username === username) ?? null;
    this.captures = this.captures.filter((capture) => capture !== found);
    return found;
  }

  clear(): void {
    for (const capture of this.captures) capture.password = "";
    this.captures = [];
  }
}
