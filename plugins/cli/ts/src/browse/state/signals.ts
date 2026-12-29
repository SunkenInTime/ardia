export const SIGNALS_KEPT = 20;
export const SIGNAL_HISTORY = 50;
export const SELF_CLOSED_KEPT = 64;
export const SIGNAL_URL = 200;
export const SIGNAL_TITLE = 80;
export const SIGNAL_MESSAGE = 200;
export const SIGNAL_NAME = 120;
export const SIGNAL_STORE_URL = 2048;
export const SIGNAL_STORE_TITLE = 256;
export const SIGNAL_STORE_MESSAGE = 2048;
export const SIGNAL_STORE_NAME = 256;
export const SIGNAL_STORE_PROMPT = 1024;
export const SIGNAL_STORE_SHORT = 64;

export type SignalKind = "popup" | "download" | "dialog" | "tab_closed";

export const SIGNAL_KINDS: ReadonlySet<string> = new Set<SignalKind>(["popup", "download", "dialog", "tab_closed"]);

export type Signal = {
  seq: number;
  kind: SignalKind;
  key: string;
  target: string;
  source: string | null;
  url: string;
  title: string;
  name: string;
  state: string;
  dialogType: string;
  message: string;
  defaultPrompt: string;
  auto: boolean;
  app: string | null;
  tab: string | null;
  quiet: boolean;
};

export type SignalFields = Partial<Omit<Signal, "seq" | "kind" | "key" | "target">> & { kind: SignalKind; key: string; target: string };

export function dialogSignalKey(targetId: string, dialogEvents: number): string {
  return `dialog\u0000${targetId}\u0000${dialogEvents}`;
}

export function downloadSignalKey(guid: string): string {
  return `download\u0000${guid}`;
}

export type SignalWaiter = { kind: SignalKind; source: string | null; after: number; resolve: (signal: Signal) => void };

const BLANK: Omit<Signal, "seq" | "kind" | "key" | "target"> = {
  source: null,
  url: "",
  title: "",
  name: "",
  state: "",
  dialogType: "",
  message: "",
  defaultPrompt: "",
  auto: false,
  app: null,
  tab: null,
  quiet: false,
};

const CONTROL_OR_SPACE = /[\u0000-\u001f\u007f-\u009f\u2028\u2029\s]/u;

export function capText(value: string, units: number): string {
  if (value.length <= units) return value;
  const out: string[] = [];
  for (const point of value) {
    if (out.length >= units) break;
    out.push(point);
  }
  return out.join("");
}

function boundFields(fields: SignalFields): SignalFields {
  const next: SignalFields = { ...fields };
  if (typeof next.url === "string") next.url = capText(next.url, SIGNAL_STORE_URL);
  if (typeof next.title === "string") next.title = capText(next.title, SIGNAL_STORE_TITLE);
  if (typeof next.name === "string") next.name = capText(next.name, SIGNAL_STORE_NAME);
  if (typeof next.message === "string") next.message = capText(next.message, SIGNAL_STORE_MESSAGE);
  if (typeof next.defaultPrompt === "string") next.defaultPrompt = capText(next.defaultPrompt, SIGNAL_STORE_PROMPT);
  if (typeof next.dialogType === "string") next.dialogType = capText(next.dialogType, SIGNAL_STORE_SHORT);
  if (typeof next.state === "string") next.state = capText(next.state, SIGNAL_STORE_SHORT);
  return next;
}

export function oneLine(value: unknown, units: number): string {
  if (units <= 0) return "";
  const full = String(value ?? "");
  const limit = Math.max(units * 16, 4096);
  const raw = full.length > limit ? full.slice(0, limit) : full;
  const out: string[] = [];
  let needSpace = false;
  let truncated = false;
  for (const point of raw) {
    if (CONTROL_OR_SPACE.test(point)) {
      if (out.length > 0) needSpace = true;
      continue;
    }
    if (needSpace) {
      if (out.length >= units) {
        truncated = true;
        break;
      }
      out.push(" ");
      needSpace = false;
    }
    if (out.length >= units) {
      truncated = true;
      break;
    }
    out.push(point);
  }
  return truncated ? `${out.slice(0, Math.max(0, units - 1)).join("")}…` : out.join("");
}

function matches(signal: Signal, kind: SignalKind, source: string | null): boolean {
  if (signal.kind !== kind) return false;
  if (signal.quiet) return source !== null && signal.source === source;
  return source === null || signal.source === source;
}

export class Signals {
  seq = 0;
  dropped = 0;
  private pending: Signal[] = [];
  private history: Signal[] = [];
  private readonly consumed = new Set<number>();
  readonly waiters = new Set<SignalWaiter>();
  private readonly closing: string[] = [];

  get size(): number {
    return this.pending.length;
  }

  selfClosing(targetId: string): void {
    if (!targetId || this.closing.includes(targetId)) return;
    this.closing.push(targetId);
    if (this.closing.length > SELF_CLOSED_KEPT) this.closing.shift();
  }

  notClosing(targetId: string): void {
    const at = this.closing.indexOf(targetId);
    if (at >= 0) this.closing.splice(at, 1);
  }

  closedBySelf(targetId: string): boolean {
    const at = this.closing.indexOf(targetId);
    if (at < 0) return false;
    this.closing.splice(at, 1);
    return true;
  }

  note(fields: SignalFields): Signal {
    const bounded = boundFields(fields);
    const known = this.pending.find((signal) => signal.key === bounded.key) ?? this.history.find((signal) => signal.key === bounded.key);
    if (known !== undefined) {
      Object.assign(known, Object.fromEntries(Object.entries(bounded).filter(([, value]) => value !== undefined && value !== "")));
      if (!known.quiet && !this.consumed.has(known.seq) && !this.pending.includes(known)) this.keep(known);
      return known;
    }
    this.seq += 1;
    const signal: Signal = { ...BLANK, ...bounded, seq: this.seq };
    this.history.push(signal);
    if (this.history.length > SIGNAL_HISTORY) {
      const gone = this.history.shift() as Signal;
      this.consumed.delete(gone.seq);
    }
    for (const waiter of [...this.waiters]) {
      if (signal.seq <= waiter.after || !matches(signal, waiter.kind, waiter.source)) continue;
      this.waiters.delete(waiter);
      this.consumed.add(signal.seq);
      waiter.resolve(signal);
      return signal;
    }
    if (!signal.quiet) this.keep(signal);
    return signal;
  }

  private keep(signal: Signal): void {
    this.pending.push(signal);
    while (this.pending.length > SIGNALS_KEPT) {
      this.pending.shift();
      this.dropped += 1;
    }
  }

  reported(key: string): void {
    this.pending = this.pending.filter((signal) => signal.key !== key);
  }

  find(key: string): Signal | undefined {
    return this.history.find((signal) => signal.key === key);
  }

  take(kind: SignalKind, source: string | null, after: number): Signal | null {
    const found = this.history.find((signal) => signal.seq > after && !this.consumed.has(signal.seq) && matches(signal, kind, source));
    if (found === undefined) return null;
    this.consumed.add(found.seq);
    this.pending = this.pending.filter((signal) => signal !== found);
    return found;
  }

  wait(kind: SignalKind, source: string | null, after: number, seconds: number, signal: AbortSignal | null = null): Promise<Signal | null> {
    const ready = this.take(kind, source, after);
    if (ready !== null) return Promise.resolve(ready);
    return new Promise<Signal | null>((resolve, reject) => {
      let timer: ReturnType<typeof setTimeout> | null = null;
      const finish = (found: Signal | null) => {
        if (timer !== null) clearTimeout(timer);
        signal?.removeEventListener("abort", abort);
        this.waiters.delete(waiter);
        resolve(found);
      };
      const waiter: SignalWaiter = { kind, source, after, resolve: finish };
      const abort = () => {
        if (timer !== null) clearTimeout(timer);
        this.waiters.delete(waiter);
        reject(signal?.reason ?? new Error("cancelled"));
      };
      if (signal?.aborted) {
        abort();
        return;
      }
      this.waiters.add(waiter);
      signal?.addEventListener("abort", abort, { once: true });
      timer = setTimeout(() => finish(null), Math.max(seconds, 0) * 1000);
    });
  }

  expecting(kind: SignalKind): boolean {
    return [...this.waiters].some((waiter) => waiter.kind === kind);
  }

  drain(): { signals: Signal[]; dropped: number } {
    const signals = this.pending;
    const dropped = this.dropped;
    this.pending = [];
    this.dropped = 0;
    return { signals, dropped };
  }
}
