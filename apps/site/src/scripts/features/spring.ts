type Values<K extends string> = Record<K, number>;

const longestFrame = 1 / 30;
const stepsPerFrame = 4;
const reduced = matchMedia("(prefers-reduced-motion: reduce)");

export const calm = () => reduced.matches;

export function springs<K extends string>(start: Values<K>, feel: { response: number; damping: number }, draw: (at: Values<K>) => void) {
  const keys = Object.keys(start) as K[];
  const at = { ...start };
  const goal = { ...start };
  const speed = Object.fromEntries(keys.map((key) => [key, 0])) as Values<K>;
  let { response, damping } = feel;
  let frame = 0;
  let last = 0;

  const tick = (now: number) => {
    const step = Math.min(longestFrame, (now - last) / 1000) / stepsPerFrame;
    last = now;
    const stiffness = (2 * Math.PI / response) ** 2;
    const friction = (4 * Math.PI * damping) / response;
    let moving = false;
    for (const key of keys) {
      for (let n = 0; n < stepsPerFrame; n++) {
        speed[key] += ((goal[key] - at[key]) * stiffness - speed[key] * friction) * step;
        at[key] += speed[key] * step;
      }
      if (Math.abs(goal[key] - at[key]) > 0.0004 || Math.abs(speed[key]) > 0.004) moving = true;
      else {
        at[key] = goal[key];
        speed[key] = 0;
      }
    }
    draw(at);
    frame = moving ? requestAnimationFrame(tick) : 0;
  };
  const wake = () => {
    if (frame) return;
    last = performance.now();
    frame = requestAnimationFrame(tick);
  };
  const jump = (next: Partial<Values<K>>) => {
    for (const key of Object.keys(next) as K[]) {
      at[key] = goal[key] = next[key]!;
      speed[key] = 0;
    }
    draw(at);
  };

  return {
    at,
    goal,
    jump,
    to(next: Partial<Values<K>>, options: { feel?: { response: number; damping: number }; speed?: Partial<Values<K>> } = {}) {
      if (calm()) return jump(next);
      if (options.feel) ({ response, damping } = options.feel);
      Object.assign(goal, next);
      Object.assign(speed, options.speed);
      wake();
    },
    kick(push: Partial<Values<K>>) {
      if (calm()) return;
      for (const key of Object.keys(push) as K[]) speed[key] += push[key]!;
      wake();
    },
  };
}

export function whenSeen(node: Element, play: () => void) {
  if (calm()) return play();
  const seen = new IntersectionObserver(
    (entries) => {
      if (!entries.some(({ isIntersecting }) => isIntersecting)) return;
      seen.disconnect();
      play();
    },
    { rootMargin: "0px 0px -30% 0px" },
  );
  seen.observe(node);
}

export function whileVisible(node: Element, change: (visible: boolean) => void) {
  new IntersectionObserver((entries) => change(entries[entries.length - 1].isIntersecting)).observe(node);
}
