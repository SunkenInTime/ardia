import { PUBLIC_SUFFIX_RULES } from "./psl.ts";

export type ParsedOrigin = { scheme: "http" | "https"; host: string; port: number; origin: string };

export type MatchMode = "origin" | "site";

export type MatchTier = "exact" | "host" | "site";

const TIER_RANK: Record<MatchTier, number> = { exact: 3, host: 2, site: 1 };

const DEFAULT_PORTS: Record<string, number> = { http: 80, https: 443 };
const ORIGIN_PATTERN = /^(https?):\/\/(?:[^@/?#\\]*@)?(\[[0-9a-f:.]+\]|[^:/?#[\]@\\]+)(?::(\d{1,5}))?(?:[/?#]|$)/i;

export function parseOrigin(url: string): ParsedOrigin | null {
  const match = ORIGIN_PATTERN.exec(url.trim());
  if (!match) return null;
  const scheme = match[1].toLowerCase() as "http" | "https";
  const host = match[2].toLowerCase().replace(/\.$/, "");
  if (!host || host.includes("..") || /[\s%\\]/.test(host)) return null;
  const port = match[3] ? Number(match[3]) : DEFAULT_PORTS[scheme];
  if (!Number.isInteger(port) || port < 1 || port > 65535) return null;
  const shownPort = port === DEFAULT_PORTS[scheme] ? "" : `:${port}`;
  return { scheme, host, port, origin: `${scheme}://${host}${shownPort}` };
}

export function isIpAddress(host: string): boolean {
  return host.startsWith("[") || /^\d{1,3}(?:\.\d{1,3}){3}$/.test(host);
}

export function isLoopback(host: string): boolean {
  return host === "localhost" || host.endsWith(".localhost") || host === "[::1]" || /^127(?:\.\d{1,3}){3}$/.test(host);
}

type SuffixRules = { exact: Set<string>; wildcard: Set<string>; exception: Set<string> };

let compiled: SuffixRules | null = null;

function suffixRules(): SuffixRules {
  if (compiled) return compiled;
  const rules: SuffixRules = { exact: new Set(), wildcard: new Set(), exception: new Set() };
  for (const rule of PUBLIC_SUFFIX_RULES) {
    if (rule.startsWith("!")) rules.exception.add(rule.slice(1));
    else if (rule.startsWith("*.")) rules.wildcard.add(rule.slice(2));
    else if (rule) rules.exact.add(rule);
  }
  compiled = rules;
  return rules;
}

export function publicSuffix(host: string): string | null {
  const name = host.toLowerCase().replace(/\.$/, "");
  if (!name || isIpAddress(name) || name.startsWith(".")) return null;
  const labels = name.split(".");
  if (labels.some((label) => !label)) return null;
  const rules = suffixRules();
  for (let at = 0; at < labels.length; at++) {
    const candidate = labels.slice(at).join(".");
    if (rules.exception.has(candidate)) return labels.slice(at + 1).join(".");
    if (rules.exact.has(candidate)) return candidate;
    if (at + 1 < labels.length && rules.wildcard.has(labels.slice(at + 1).join("."))) return candidate;
  }
  return labels[labels.length - 1];
}

export function registrableDomain(host: string): string | null {
  if (isIpAddress(host) || isLoopback(host)) return null;
  const suffix = publicSuffix(host);
  if (!suffix) return null;
  const labels = host.toLowerCase().replace(/\.$/, "").split(".");
  const size = suffix.split(".").length;
  if (labels.length <= size) return null;
  return labels.slice(-(size + 1)).join(".");
}

export function fillable(page: ParsedOrigin): boolean {
  return page.scheme === "https" || isLoopback(page.host);
}

function withoutWww(host: string): string {
  return host.startsWith("www.") ? host.slice(4) : host;
}

function portsAgree(saved: ParsedOrigin, page: ParsedOrigin): boolean {
  if (saved.scheme === page.scheme) return saved.port === page.port;
  return saved.scheme === "http" && page.scheme === "https" && saved.port === 80 && page.port === 443;
}

export function matchTier(savedUrl: string, pageUrl: string, mode: MatchMode = "origin"): MatchTier | null {
  const saved = parseOrigin(savedUrl);
  const page = parseOrigin(pageUrl);
  if (!saved || !page || !fillable(page)) return null;
  if (saved.scheme === "https" && page.scheme !== "https") return null;
  if (!portsAgree(saved, page)) return null;
  if (saved.host === page.host) return saved.scheme === page.scheme ? "exact" : "host";
  const savedSite = registrableDomain(saved.host);
  const pageSite = registrableDomain(page.host);
  const sameSite = savedSite !== null && savedSite === pageSite;
  if (sameSite && withoutWww(saved.host) === withoutWww(page.host)) return "host";
  return mode === "site" && sameSite ? "site" : null;
}

export type Matchable = { id: string; urls: string[]; match?: MatchMode; lastUsedAt?: number };

export type Ranked<T> = { item: T; tier: MatchTier };

export function rankMatches<T extends Matchable>(items: T[], pageUrl: string): Ranked<T>[] {
  const ranked: Ranked<T>[] = [];
  for (const item of items) {
    let best: MatchTier | null = null;
    for (const url of item.urls) {
      const tier = matchTier(url, pageUrl, item.match ?? "origin");
      if (tier && (!best || TIER_RANK[tier] > TIER_RANK[best])) best = tier;
    }
    if (best) ranked.push({ item, tier: best });
  }
  return ranked.sort((a, b) => TIER_RANK[b.tier] - TIER_RANK[a.tier] || (b.item.lastUsedAt ?? 0) - (a.item.lastUsedAt ?? 0));
}

export function sameOrigin(a: string, b: string): boolean {
  const left = parseOrigin(a);
  const right = parseOrigin(b);
  return left !== null && right !== null && left.origin === right.origin;
}
