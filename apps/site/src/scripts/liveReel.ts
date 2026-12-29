import { springs } from "./features/spring";

type Box = Partial<Record<(typeof SIDES)[number], string>>;
type Shot = { steps: string; camera: { zoom: number; x: number; y: number }; spots: [Box, Box] | null; sides: [string, string] | null };
type Demo = Window & { ardiaShowChange?: (scene: string, amount: number) => void; __ardiaDemoReady?: boolean };

const LOGICAL_WIDTH = 1200;
const NARROW_LOGICAL_WIDTH = 620;
const NARROW = 640;
const TURN_FROM = 0.32;
const TURN_TO = 0.62;
const SIDES = ["left", "right", "top", "bottom", "width", "height"] as const;
const ARRIVE_MS = 420;
const AFTER_AT = 0.86;
const BEFORE_AT = 0.12;
const STEPS = 60;
const PIN_AT = 0.04;

const reduced = matchMedia("(prefers-reduced-motion: reduce)");
const reel = document.querySelector<HTMLElement>("[data-live-reel]")!;
const viewer = reel.querySelector<HTMLElement>("[data-viewer]")!;
const sides = [...viewer.querySelectorAll<HTMLButtonElement>("[data-side]")];
const spot = viewer.querySelector<HTMLElement>("[data-spot]")!;
const screen = reel.querySelector<HTMLElement>("[data-screen]")!;
const camera = reel.querySelector<HTMLElement>("[data-camera]")!;
const frame = camera.querySelector("iframe")!;
const layer = reel.querySelector<HTMLElement>("[data-layer]")!;
const props = [...layer.querySelectorAll<HTMLElement>("[data-props]")];
const toggle = viewer.querySelector<HTMLElement>("[data-switch]")!;
const shots: Shot[] = JSON.parse(reel.querySelector("[data-shots]")!.textContent!);
const captions = [...reel.querySelectorAll<HTMLElement>("[data-stop]")];
const jumps = [...reel.querySelectorAll<HTMLButtonElement>("[data-jump]")];

let current = -1;
let amount = -1;
let demo: Demo | undefined;
let pinned = false;
let touched = false;
let arriving = 0;
let destination: number | undefined;

const view = springs({ zoom: 1, x: 0, y: 0 }, { response: 0.62, damping: 1 }, ({ zoom, x, y }) => {
  const shift = (1 - zoom) * 100;
  camera.style.transform = `translate(${(x * shift).toFixed(3)}%, ${(y * shift).toFixed(3)}%) scale(${zoom.toFixed(4)})`;
});

function point(cut = false) {
  const spots = shots[current]?.spots;
  spot.toggleAttribute("data-on", !!spots);
  if (!spots) return;
  if (cut) spot.style.transition = "none";
  const box = spots[amount >= 0.5 ? 1 : 0];
  for (const side of SIDES) spot.style.setProperty(side, box[side] ?? "auto");
  if (!cut) return;
  spot.getBoundingClientRect();
  spot.style.transition = "";
}

const look = () => {
  viewer.toggleAttribute("data-looking", pinned && !touched && !!shots[current]?.sides);
  viewer.toggleAttribute("data-touched", touched);
};

function fit() {
  const { clientWidth: width, clientHeight: height } = screen;
  const logical = width < NARROW ? NARROW_LOGICAL_WIDTH : LOGICAL_WIDTH;
  const scale = width / logical;
  screen.style.setProperty("--logical", String(logical));
  frame.style.width = `${logical}px`;
  frame.style.height = `${height / scale}px`;
  frame.style.transform = `scale(${scale})`;
  layer.style.width = `${logical}px`;
  layer.style.height = `${height / scale}px`;
  layer.style.transform = `scale(${scale})`;
}

function show() {
  if (demo && current >= 0) demo.ardiaShowChange?.(shots[current].steps, amount);
}

function place(index: number) {
  const past = current;
  current = index;
  captions.forEach((caption, i) => {
    caption.toggleAttribute("data-current", i === index);
    caption.style.setProperty("--from", i < index ? "-1" : "1");
  });
  jumps.forEach((jump, i) => (i === index ? jump.setAttribute("aria-current", "step") : jump.removeAttribute("aria-current")));
  const { sides: names } = shots[index];
  toggle.toggleAttribute("data-idle", !names);
  if (names) sides.forEach((side) => (side.querySelector("[data-label]")!.textContent = names[side.dataset.side === "after" ? 1 : 0]));
  props.forEach((group, i) => group.toggleAttribute("data-current", i === index));
  touched = false;
  look();
  frameShot(past < 0);
  clearTimeout(arriving);
  if (reduced.matches) return arrive();
  viewer.setAttribute("data-arriving", "");
  arriving = window.setTimeout(arrive, ARRIVE_MS);
}

function arrive() {
  point(!reduced.matches);
  viewer.removeAttribute("data-arriving");
}

function frameShot(cut = false) {
  const { zoom, x, y } = shots[current].camera;
  const next = { zoom: pinned ? zoom : 1, x, y };
  if (cut || reduced.matches) view.jump(next);
  else view.to(next);
}

const span = () => (reel.offsetHeight - innerHeight) / captions.length;

function read() {
  const gone = -reel.getBoundingClientRect().top / span();
  const travelled = Math.min(captions.length - 0.001, Math.max(0, gone));
  const index = Math.floor(travelled);
  const turned = Math.min(1, Math.max(0, (travelled - index - TURN_FROM) / (TURN_TO - TURN_FROM)));
  const next = Math.round(turned * STEPS) / STEPS;
  if (pinned !== gone > PIN_AT && current >= 0) {
    pinned = gone > PIN_AT;
    look();
    frameShot();
  }
  if (index === current && next === amount) return;
  const flipped = next >= 0.5 !== amount >= 0.5;
  amount = next;
  if (index !== current) place(index);
  else if (flipped) point();
  viewer.toggleAttribute("data-after", next >= 0.5);
  sides.forEach((side) => side.setAttribute("aria-pressed", String((side.dataset.side === "after") === next >= 0.5)));
  show();
}

function go(index: number, at: number) {
  const top = reel.getBoundingClientRect().top + scrollY + (index + at) * span();
  destination = !reduced.matches && "onscrollend" in window && Math.abs(top - scrollY) > 1 ? top : undefined;
  scrollTo({ top, behavior: reduced.matches ? "instant" : "smooth" });
}

sides.forEach((side) => side.addEventListener("click", () => go(current, side.dataset.side === "after" ? AFTER_AT : BEFORE_AT)));
jumps.forEach((jump, index) => jump.addEventListener("click", () => go(index, BEFORE_AT)));

addEventListener("message", (event: MessageEvent<{ type?: string } | null>) => {
  if (event.source !== frame.contentWindow || event.origin !== location.origin || event.data?.type !== "ardia-demo:ready" || demo) return;
  demo = frame.contentWindow as Demo;
  const style = demo.document.createElement("style");
  style.textContent = "[data-page] { pointer-events: none; }";
  demo.document.head.append(style);
  demo.document.addEventListener(
    "pointerdown",
    () => {
      touched = true;
      look();
    },
    { capture: true, passive: true },
  );
  screen.setAttribute("data-ready", "");
  show();
});

let queued = 0;
const queue = () => {
  queued ||= requestAnimationFrame(() => {
    queued = 0;
    read();
  });
};
addEventListener("scroll", queue, { passive: true });
addEventListener("scrollend", () => {
  destination = undefined;
});
reduced.addEventListener("change", () => {
  if (!reduced.matches) return;
  if (destination !== undefined) {
    scrollTo({ top: destination, behavior: "instant" });
    destination = undefined;
    read();
  }
  clearTimeout(arriving);
  frameShot(true);
  arrive();
});
new ResizeObserver(() => {
  fit();
  queue();
}).observe(screen);
fit();
read();
frame.src = frame.dataset.src!;
