export type Started = { id: number };

export type Launch = {
  read: () => Promise<unknown>;
  start: (stored: unknown) => Promise<Started>;
  kill: (id: number) => void;
};

export class Turns {
  token = 0;

  begin(): number {
    this.token += 1;
    return this.token;
  }

  cancel(): void {
    this.token += 1;
  }

  live(token: number): boolean {
    return token === this.token;
  }
}

export type ActiveRun = { id: number; stopped: boolean };

export function acceptsOutput(run: ActiveRun, eventId: number): boolean {
  return run.id !== 0 && !run.stopped && eventId === run.id;
}

export async function launch(turns: Turns, token: number, steps: Launch): Promise<Started | null> {
  const stored = await steps.read();
  if (!turns.live(token)) return null;
  const started = await steps.start(stored);
  if (!turns.live(token)) {
    steps.kill(started.id);
    return null;
  }
  return started;
}

export type Replayed<O, E> = { kind: "output"; event: O } | { kind: "exit"; event: E };

export type Adopt<O, E> = {
  closeStdin: (id: number) => unknown;
  hear: (event: O) => void;
  finish: (event: E) => void;
};

export function adopt<O extends { id: number }, E extends { id: number }>(
  id: number,
  early: Replayed<O, E>[],
  steps: Adopt<O, E>,
): void {
  try {
    steps.closeStdin(id);
  } catch {}
  for (const item of early) {
    if (item.event.id !== id) continue;
    if (item.kind === "output") steps.hear(item.event);
    else steps.finish(item.event);
  }
}
