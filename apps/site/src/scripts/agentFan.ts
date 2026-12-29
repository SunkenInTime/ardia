export {};

const STIFFNESS = 340;
const DAMPING = 25;
const STEP = 1 / 240;
const LIFT = 8;
const PART = 10;
const GROW = 0.07;
const PRESS = 0.09;
const REACH = 1.25;
const CHOSEN = 0.6;

const fan = document.querySelector<HTMLElement>("[data-agent-fan]")!;
const calm = matchMedia("(prefers-reduced-motion: reduce)");
const tiles = [...fan.children].map((el, index, all) => ({
  el: el as HTMLElement,
  turn: index - (all.length - 1) / 2,
  raise: { value: el.querySelector('[aria-pressed="true"]') ? CHOSEN : 0, speed: 0, goal: 0 },
  part: { value: 0, speed: 0, goal: 0 },
  press: { value: 0, speed: 0, goal: 0 },
}));
type Spring = (typeof tiles)[number]["raise"];

let frame = 0;
let last = 0;

function advance(spring: Spring, seconds: number) {
  for (let left = seconds; left > 0; left -= STEP) {
    const dt = Math.min(STEP, left);
    spring.speed += ((spring.goal - spring.value) * STIFFNESS - spring.speed * DAMPING) * dt;
    spring.value += spring.speed * dt;
  }
  if (Math.abs(spring.goal - spring.value) > 0.001 || Math.abs(spring.speed) > 0.01) return true;
  spring.value = spring.goal;
  spring.speed = 0;
  return false;
}

function tick(now: number) {
  const seconds = Math.min(0.05, (now - last) / 1000);
  last = now;
  let moving = false;
  for (const { el, turn, raise, part, press } of tiles) {
    for (const spring of [raise, part, press]) moving = advance(spring, seconds) || moving;
    const x = part.value * PART;
    const y = turn * turn * 1.2 * (1 - raise.value) - raise.value * LIFT;
    const scale = 1 + raise.value * GROW - press.value * PRESS;
    el.style.transform = `translate(${x.toFixed(2)}px, ${y.toFixed(2)}px) rotate(${(turn * 5 * (1 - raise.value)).toFixed(2)}deg) scale(${scale.toFixed(4)})`;
  }
  frame = moving ? requestAnimationFrame(tick) : 0;
  if (moving || fan.hasAttribute("data-open")) return;
  for (const { el } of tiles) {
    el.style.removeProperty("transform");
    delete el.dataset.front;
  }
}

function wake() {
  if (calm.matches) {
    cancelAnimationFrame(frame);
    frame = 0;
    const open = fan.hasAttribute("data-open");
    for (const { el, raise, part, press } of tiles) {
      el.style.removeProperty("transform");
      if (!open) delete el.dataset.front;
      for (const spring of [raise, part, press]) {
        spring.value = spring.goal;
        spring.speed = 0;
      }
    }
  } else if (!frame) {
    last = performance.now();
    frame = requestAnimationFrame(tick);
  }
}

function point(event: PointerEvent) {
  const x = event.clientX - fan.getBoundingClientRect().left;
  const pitch = tiles[1].el.offsetLeft - tiles[0].el.offsetLeft;
  const offsets = tiles.map(({ el }) => (el.offsetLeft + el.offsetWidth / 2 - x) / pitch);
  const front = offsets.reduce((best, offset, index) => (Math.abs(offset) < Math.abs(offsets[best]) ? index : best), 0);
  tiles.forEach(({ el, raise, part, press }, index) => {
    const near = Math.max(0, 1 - Math.abs(offsets[index]) / REACH);
    raise.goal = near * near * (3 - 2 * near);
    part.goal = Math.max(-1, Math.min(1, offsets[index]));
    press.goal = index === front && event.buttons ? 1 : 0;
    el.toggleAttribute("data-front", index === front);
  });
  fan.setAttribute("data-open", "");
  wake();
}

function release() {
  for (const { press } of tiles) press.goal = 0;
  wake();
}

function rest() {
  for (const { el, raise, part, press } of tiles) {
    raise.goal = el.querySelector('[aria-pressed="true"]') ? CHOSEN : 0;
    part.goal = press.goal = 0;
  }
  wake();
}

function close() {
  if (!fan.hasAttribute("data-open")) return;
  fan.removeAttribute("data-open");
  rest();
}

fan.addEventListener("click", () => {
  if (!fan.hasAttribute("data-open")) rest();
});
fan.addEventListener("pointermove", point);
fan.addEventListener("pointerdown", point);
fan.addEventListener("pointerup", release);
fan.addEventListener("pointercancel", close);
fan.addEventListener("pointerleave", (event) => {
  if (event.pointerType === "mouse") close();
});
document.addEventListener("pointerdown", (event) => {
  if (!fan.contains(event.target as Node)) close();
});
calm.addEventListener("change", wake);

export {};
