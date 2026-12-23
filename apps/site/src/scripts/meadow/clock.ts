export const DAY_MOVE_MS = 2850;

export const DEFAULT_TIMING = {
  revealMs: 900,
  sunriseHoldMs: 300,
  sunriseMs: DAY_MOVE_MS,
  cycleRate: 1,
  windRate: 1,
  wildlifeRate: 1,
};

export const HERO_TIMING = {
  revealMs: 1350,
  sunriseHoldMs: 1500,
  sunriseMs: 7200,
  cycleRate: 0.48,
  windRate: 0.52,
  wildlifeRate: 0.6,
};

let startedAt: number | null = null;

export function startSunrise(hero: HTMLElement) {
  if (startedAt !== null) return;
  startedAt = performance.now();
  hero.dataset.sunrise = "run";
}

export function resetSunrise() {
  startedAt = null;
}

export function sunriseElapsed(now = performance.now()) {
  return startedAt === null ? 0 : now - startedAt;
}

export function easeInOutSine(t: number) {
  const x = Math.min(1, Math.max(0, t));
  return (1 - Math.cos(Math.PI * x)) / 2;
}

export function sunriseProgress(elapsed: number, timing = DEFAULT_TIMING) {
  return easeInOutSine((elapsed - timing.sunriseHoldMs) / timing.sunriseMs);
}
