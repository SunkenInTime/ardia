import { AsyncLocalStorage } from "node:async_hooks";
import { Cancelled, sleep, untilCancelled } from "../cdp/cancel.ts";
import { BrowseError, ConnectionLost } from "../daemon-errors.ts";
import { closeFd, takeLock } from "../paths.ts";
import type { Page } from "./page.ts";

export const FRONT_LOCK = ".front.lock";
const LOCK_RETRY = 0.02;
const LOCK_WAIT = 15;

async function lockFront(dir: number | null): Promise<number | null> {
  if (dir === null) return null;
  const deadline = performance.now() + LOCK_WAIT * 1000;
  for (;;) {
    const lock = takeLock(FRONT_LOCK, dir);
    if (lock !== null || performance.now() >= deadline) return lock;
    await sleep(LOCK_RETRY);
  }
}

export class Front {
  private readonly shown = new Set<string>();
  private readonly pressing = new Set<string>();
  private lock: number | null = null;
  private busy = false;
  private last: Promise<void> = Promise.resolve();

  constructor(readonly all: boolean, private readonly dir: number | null, readonly putInFront: (page: Page) => Promise<void>) {}

  covers(targetId: string): boolean {
    return this.all || this.shown.has(targetId);
  }

  keepShown(targetId: string): void {
    this.shown.add(targetId);
  }

  notePressing(targetId: string, pressing: boolean): void {
    if (pressing) this.pressing.add(targetId);
    else this.letGo(targetId);
  }

  letGo(targetId: string): void {
    if (this.pressing.delete(targetId) && this.pressing.size === 0 && !this.busy) this.unlock();
  }

  async turn(): Promise<() => void> {
    const before = this.last;
    let next: () => void = () => {};
    this.last = new Promise((resolve) => (next = resolve));
    try {
      await untilCancelled(before);
      this.lock ??= await lockFront(this.dir);
    } catch (error) {
      void before.then(next);
      throw error;
    }
    this.busy = true;
    return () => {
      this.busy = false;
      if (this.pressing.size === 0) this.unlock();
      next();
    };
  }

  close(): void {
    this.pressing.clear();
    this.unlock();
  }

  private unlock(): void {
    if (this.lock !== null) closeFd(this.lock);
    this.lock = null;
  }
}

class Turn {
  private release: (() => void) | null = null;
  private over = false;
  private readonly refused = new Set<string>();
  private inFront: string | null = null;

  constructor(readonly front: Front) {}

  get taken(): boolean {
    return this.release !== null;
  }

  async bring(page: Page): Promise<boolean> {
    if (this.refused.has(page.targetId)) return false;
    await this.take();
    page.shownAt = 0;
    if (this.inFront === page.targetId && !(await page.hidden())) return true;
    this.refused.add(page.targetId);
    try {
      await this.front.putInFront(page);
    } catch (error) {
      if (error instanceof ConnectionLost || !(error instanceof BrowseError)) throw error;
      return false;
    }
    if (await page.hidden()) return false;
    this.refused.delete(page.targetId);
    this.inFront = page.targetId;
    return true;
  }

  async take(): Promise<void> {
    if (this.release !== null) return;
    const release = await this.front.turn();
    if (this.over) {
      release();
      throw new Cancelled();
    }
    this.release = release;
  }

  pass(): void {
    this.release?.();
    this.release = null;
    this.inFront = null;
  }

  end(): void {
    this.over = true;
    this.pass();
  }
}

const turns = new AsyncLocalStorage<Turn>();

export function currentFront(): Front | null {
  return turns.getStore()?.front ?? null;
}

export async function withFront<T>(front: Front, work: () => Promise<T>): Promise<T> {
  if (turns.getStore()?.taken) return work();
  const turn = new Turn(front);
  try {
    return await turns.run(turn, work);
  } finally {
    turn.end();
  }
}

export async function whileInFront<T>(dir: number | null, work: () => Promise<T>): Promise<T> {
  const turn = turns.getStore();
  if (turn?.taken) return work();
  if (turn !== undefined) {
    await turn.take();
    try {
      return await work();
    } finally {
      turn.pass();
    }
  }
  const lock = await lockFront(dir);
  try {
    return await work();
  } finally {
    if (lock !== null) closeFd(lock);
  }
}

export function keepShown(page: Page): void {
  turns.getStore()?.front.keepShown(page.targetId);
}

export async function comeForward(page: Page): Promise<boolean> {
  const turn = turns.getStore();
  return turn !== undefined && turn.front.covers(page.targetId) && (await turn.bring(page));
}

export function notePressing(page: Page, pressing: boolean): void {
  turns.getStore()?.front.notePressing(page.targetId, pressing);
}

export function passFront(): void {
  turns.getStore()?.pass();
}
