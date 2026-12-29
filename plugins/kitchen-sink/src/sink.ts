export type BridgeMessage = {
  client: number;
  topic: string;
  payload: unknown;
  source: "background" | "content";
  requestId: number | null;
};

export type Feed = { at: number; line: string }[];

export const FEED_LIMIT = 50;
export const SINK_THEME = "sink";

export function hostOf(url: string): string {
  try {
    return new URL(url).host;
  } catch {
    return "";
  }
}

export function describe(message: BridgeMessage): string {
  const from = message.source === "background" ? "extension" : message.source;
  return `${from} #${message.client} → ${message.topic}`;
}

export function appendFeed(feed: Feed, line: string, at: number): Feed {
  const next = [...feed, { at, line }];
  return next.length > FEED_LIMIT ? next.slice(next.length - FEED_LIMIT) : next;
}

export function answerFor(message: BridgeMessage): unknown {
  if (message.topic === "page-seen") {
    const payload = (message.payload ?? {}) as { host?: unknown };
    const host = typeof payload.host === "string" ? payload.host : "this page";
    return { label: `Kitchen Sink on ${host}` };
  }
  return { ok: true };
}

export function chunks(text: string, size: number): string[] {
  const words = text.split(/\s+/).filter(Boolean);
  const out: string[] = [];
  for (let at = 0; at < words.length; at += Math.max(1, size)) {
    out.push(words.slice(at, at + Math.max(1, size)).join(" "));
  }
  return out;
}

export function badgeCss(color: string): string {
  return `.kitchen-sink-badge { position: fixed; right: 16px; bottom: 16px; z-index: 2147483647; padding: 6px 12px; border-radius: 999px; background: ${color}; color: #ffffff; font: 600 12px/1.4 system-ui, sans-serif; }`;
}

export function nextTheme(current: string | null): string | null {
  return current === SINK_THEME ? null : SINK_THEME;
}
