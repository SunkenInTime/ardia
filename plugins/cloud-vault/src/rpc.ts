export const JOB_TIMEOUT_MS = 30_000;
export const MAX_QUEUED_JOBS = 256;

export type Job = { id: number; op: string; args: Record<string, unknown> };

type Waiting = { job: Job; at: number; client: number | null; resolve: (value: unknown) => void; reject: (error: Error) => void };

export type Reply = (client: number, requestId: number, payload: unknown) => void;

export class CryptoQueue {
  reply: Reply;
  now: () => number;
  nextId = 1;
  queued: Waiting[] = [];
  inflight = new Map<number, Waiting>();
  waiters: { client: number; requestId: number }[] = [];

  constructor(reply: Reply, now: () => number = Date.now) {
    this.reply = reply;
    this.now = now;
  }

  get ready(): boolean {
    return this.waiters.length > 0;
  }

  call(op: string, args: Record<string, unknown>): Promise<unknown> {
    if (this.queued.length >= MAX_QUEUED_JOBS) return Promise.reject(new Error("too many crypto operations are waiting"));
    return new Promise((resolve, reject) => {
      this.queued.push({ job: { id: this.nextId++, op, args }, at: this.now(), client: null, resolve, reject });
      this.dispatch();
    });
  }

  private dispatch(): void {
    while (this.queued.length > 0 && this.waiters.length > 0) {
      const waiter = this.waiters.shift() as { client: number; requestId: number };
      const next = this.queued.shift() as Waiting;
      try {
        this.reply(waiter.client, waiter.requestId, next.job);
        next.client = waiter.client;
        this.inflight.set(next.job.id, next);
      } catch {
        this.queued.unshift(next);
      }
    }
  }

  wait(client: number, requestId: number): void {
    this.waiters = this.waiters.filter((waiter) => waiter.client !== client);
    this.waiters.push({ client, requestId });
    this.dispatch();
  }

  result(client: number, payload: unknown): void {
    const fields = (payload ?? {}) as { id?: unknown; ok?: unknown; result?: unknown; error?: unknown };
    if (typeof fields.id !== "number") return;
    const waiting = this.inflight.get(fields.id);
    if (!waiting || waiting.client !== client) return;
    this.inflight.delete(fields.id);
    if (fields.ok === true) waiting.resolve(fields.result);
    else waiting.reject(new Error(typeof fields.error === "string" ? fields.error.slice(0, 200) : "the crypto engine failed"));
  }

  disconnected(client: number): void {
    this.waiters = this.waiters.filter((waiter) => waiter.client !== client);
    for (const [id, waiting] of this.inflight) {
      if (waiting.client !== client) continue;
      this.inflight.delete(id);
      waiting.reject(new Error("the Cloud Vault companion disconnected"));
    }
  }

  expire(): void {
    const cutoff = this.now() - JOB_TIMEOUT_MS;
    const stale = (waiting: Waiting) => waiting.at < cutoff;
    for (const waiting of this.queued.filter(stale)) waiting.reject(new Error("the Cloud Vault companion isn't answering"));
    this.queued = this.queued.filter((waiting) => !stale(waiting));
    for (const [id, waiting] of this.inflight) {
      if (!stale(waiting)) continue;
      this.inflight.delete(id);
      waiting.reject(new Error("the Cloud Vault companion isn't answering"));
    }
  }
}
