import { calm, springs } from "./spring";

type Wait = (ms: number) => Promise<void>;
export type Scene = { card: HTMLElement; reset: () => void; play: (wait: Wait) => Promise<void>; stop?: () => void };
type Loop = { card: HTMLElement; run: (playing: boolean) => void };

class Stopped extends Error {}

const settle = 700;
const between = 500;
const handBack = 3000;

export function conduct(scenes: Scene[], loops: Loop[]) {
  if (calm()) return { yield: () => {} };
  const seen = new Set<Element>();
  let current = -1;
  let cued = -1;
  let playing = false;
  let run = 0;
  let handOff = 0;
  let timers: { id: number; stop: () => void }[] = [];

  const halt = () => {
    run++;
    playing = false;
    for (const { id, stop } of timers.splice(0)) {
      clearTimeout(id);
      stop();
    }
    scenes[current]?.stop?.();
  };

  const start = async () => {
    const mine = ++run;
    playing = true;
    const wait: Wait = (ms) =>
      new Promise((done, fail) => {
        if (mine !== run) return fail(new Stopped());
        const timer = { id: 0, stop: () => fail(new Stopped()) };
        timer.id = window.setTimeout(() => {
          timers = timers.filter((other) => other !== timer);
          done();
        }, ms);
        timers.push(timer);
      });
    try {
      for (;;) {
        const order = scenes.map((_, index) => (current + 1 + index) % scenes.length);
        const next = cued >= 0 ? cued : order.find((index) => seen.has(scenes[index].card));
        cued = -1;
        if (next === undefined) {
          playing = false;
          return;
        }
        current = next;
        const scene = scenes[current];
        scene.reset();
        await wait(settle);
        await scene.play(wait);
        scene.stop?.();
        await wait(between);
      }
    } catch (error) {
      if (!(error instanceof Stopped)) throw error;
    }
  };

  const review = () => {
    for (const { card, run: loop } of loops) loop(seen.has(card));
    if (!scenes.some(({ card }) => seen.has(card))) return halt();
    if (handOff || (playing && seen.has(scenes[current].card))) return;
    halt();
    void start();
  };

  const observer = new IntersectionObserver(
    (entries) => {
      for (const { target, isIntersecting } of entries) {
        if (isIntersecting) seen.add(target);
        else seen.delete(target);
      }
      review();
    },
    { threshold: 0.6 },
  );
  for (const { card } of [...scenes, ...loops]) observer.observe(card);

  scenes.forEach(({ card }, index) => {
    card.addEventListener("pointerenter", (event) => {
      if (event.pointerType !== "mouse" || handOff || (playing && current === index)) return;
      halt();
      cued = index;
      void start();
    });
  });

  return {
    yield() {
      halt();
      clearTimeout(handOff);
      handOff = window.setTimeout(() => {
        handOff = 0;
        review();
      }, handBack);
    },
  };
}

export function hand(node: HTMLElement) {
  const body = springs({ x: 0, y: 0 }, { response: 0.78, damping: 1 }, ({ x, y }) => {
    node.style.transform = `translate3d(${x.toFixed(2)}px, ${y.toFixed(2)}px, 0)`;
  });
  return {
    at: body.at,
    show(x: number, y: number) {
      if (!node.hasAttribute("data-shown")) body.jump({ x, y });
      node.setAttribute("data-shown", "");
    },
    glide: (x: number, y: number) => body.to({ x, y }),
    place: (x: number, y: number) => body.jump({ x, y }),
    press: () => node.setAttribute("data-pressed", ""),
    release: () => node.removeAttribute("data-pressed"),
    hide() {
      node.removeAttribute("data-shown");
      node.removeAttribute("data-pressed");
    },
  };
}

export function sweep(ms: number, ease: (t: number) => number, draw: (t: number) => void, alive: () => boolean) {
  return new Promise<void>((done) => {
    const from = performance.now();
    const tick = (now: number) => {
      if (!alive()) return done();
      const t = Math.min(1, Math.max(0, (now - from) / ms));
      draw(ease(t));
      if (t < 1) requestAnimationFrame(tick);
      else done();
    };
    requestAnimationFrame(tick);
  });
}

export const smooth = (t: number) => (t < 0.5 ? 4 * t ** 3 : 1 - (2 - 2 * t) ** 3 / 2);
