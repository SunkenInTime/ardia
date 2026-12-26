import { NOTES } from "../data/demoNotes";
import { base } from "../data/site";

type Note = keyof typeof NOTES;
type Point = readonly [number, number];

interface Tab {
  id: string;
  key: string | null;
  blank: boolean;
  top: number | null;
  tile: boolean;
  folder: string | null;
  split: string | null;
  active: boolean;
}

interface Split {
  id: string;
  top: number | null;
  tabs: string[];
}

interface Folder {
  id: string;
  name: string;
  top: number | null;
  open: boolean;
  tabs: string[];
}

interface Story {
  profiles: string[];
  profile: number;
  page: "none" | "new" | "site" | "other";
  sidebar: boolean;
  list: [number, number];
  busy: boolean;
  tabs: Tab[];
  splits: Split[];
  folders: Folder[];
  drag: { tab: string; split: string | null; zone: boolean } | null;
}

interface Told {
  still?: boolean;
  left: number;
  covered: boolean;
  closed: boolean;
  size: [number, number];
  story?: Story;
}

interface Placement {
  note?: Note;
  at?: Point;
  scale?: number;
  tilt?: number;
  ring?: { at: Point; size: Point };
  arrow?: { from: Point; via: Point; to: Point; loop?: number };
  halo?: boolean;
  beckon?: Point;
  act?: { label: string; run: () => Promise<void> | void };
}

type Visible<T> = T & { top: number };

const ROW = 34;
const ROW_MIDDLE = ROW / 2;
const LIST_FADE = 18;
const NEW_TAB = 40;
const DOTS = 23;
const DOT_GAP = 26;
const TEXT = 0.545;
const NARROW = 600;
const SETTLE = 320;
const PATIENCE = 7000;
const TRIP = "Kyoto trip";
const SWIPE_AT = { clientX: 120, clientY: 560 };

const demo = document.querySelector<HTMLElement>("[data-demo]");
const frame = demo?.querySelector<HTMLIFrameElement>(".demo-frame");
const layer = demo?.querySelector<HTMLElement>("[data-demo-notes]");
const stage = demo?.closest<HTMLElement>(".scene-stage");
const paper = layer?.querySelector("svg");
const ink = layer?.querySelector<SVGGElement>("[data-ink]");
const button = layer?.querySelector<HTMLButtonElement>("[data-note-button]");
const words = new Map([...(layer?.querySelectorAll<SVGGElement>("[data-note]") ?? [])].map((group) => [group.dataset.note as Note, group]));

const fresh = () => ({ opened: false, paired: false, tries: 0, saved: false, worked: false, waited: false, typed: false });

let memory = fresh();
let told: Told | undefined;
let held: Told | undefined;
let early: Point | undefined;
let shown = "";
let wanted = "";
let settling = 0;
let patience = 0;
let performing = false;
let reading: string | undefined;
let current: Placement | undefined;

const openPage = (story: Story) => JSON.stringify([story.profile, story.page, story.splits.length, story.tabs.find(({ active }) => active)?.id]);

const mix = (from: number, to: number, t: number) => from + (to - from) * t;
const bound = (value: number, low: number, high: number) => Math.min(Math.max(value, low), Math.max(low, high));

function sizeOf(note: Note, scale = TEXT) {
  const { width = 0, height = 0 } = words.get(note)?.dataset ?? {};
  return [Number(width) * scale, Number(height) * scale] as const;
}

function learn(story: Story) {
  const active = story.tabs.find((tab) => tab.active);
  const folderOf = new Map(story.tabs.map((tab) => [tab.id, tab.folder]));
  const paired = story.splits.length > 0;
  if (story.profile === 0) {
    memory.opened ||= story.page === "site" && active?.key !== "ardia";
    if (paired !== memory.paired) memory.tries += Number(paired);
    memory.paired = paired;
  }
  memory.saved ||= story.splits.some((split) => split.tabs.some((id) => folderOf.get(id)));
  memory.worked ||= story.profile !== 0;
  if (story.page !== "new") memory.typed = false;
}

function place({ left, covered, closed, size: [width, height], story }: Told): Placement | undefined {
  if (!story || story.busy) return;
  const narrow = width - left < NARROW;
  const room = width - left;
  const visible = <T extends { top: number | null }>(rows: T[]) =>
    rows.filter((row): row is Visible<T> => row.top !== null && row.top >= story.list[0] + LIST_FADE && row.top + ROW <= story.list[1] - NEW_TAB);
  const middle = (row: { top: number }) => row.top + ROW_MIDDLE;
  const rowOf = (row: { top: number }): Point => [left * 0.36, middle(row)];
  const ringed = (row: { top: number }) => ({ at: [left * 0.43, middle(row)] as Point, size: [left * 0.41, 21] as Point });
  const folders = visible(story.folders);
  const splitUp = !story.splits.length && !memory.saved && memory.tries < 2;
  const folder = folders.find(({ name }) => name === TRIP) ?? folders[0];

  if (story.drag) {
    if (story.drag.zone) return;
    const { tab: held, split } = story.drag;
    if (![...story.tabs, ...story.splits].some(({ id }) => id === (split ?? held))) return;
    if (split ?? story.tabs.find(({ id }) => id === held)?.split) return folder && !memory.saved ? { ring: ringed(folder) } : undefined;
    if (!splitUp) return;
    const [wide, tall] = sizeOf("drop");
    return narrow
      ? { note: "drop", at: [left + (room - wide) / 2, height - tall - 96], halo: true, arrow: { from: [left + room / 2 + 10, height - 92], via: [left + room / 2 + 26, height - 62], to: [left + room / 2 + 4, height - 26] } }
      : { note: "drop", at: [width - wide - 122, height * 0.56], tilt: -5, halo: true, arrow: { from: [width - 116, height * 0.56 + tall * 0.55], via: [width - 66, height * 0.56 + tall * 0.7], to: [width - 34, height * 0.5] } };
  }
  if (covered) return;

  if (!story.sidebar) {
    const [, tall] = sizeOf("hiding");
    const top = height * 0.42;
    return {
      note: "hiding", at: [84, top], tilt: -4, halo: true,
      arrow: { from: [76, top + tall * 0.6], via: [44, top + tall * 0.95], to: [12, top + tall * 0.62] },
      beckon: [-6, 0],
      act: { label: "Show the sidebar", run: showSidebar },
    };
  }

  const listEnd = Math.max(story.list[0], ...[...visible(story.tabs), ...visible(story.splits), ...folders].map(({ top }) => top + ROW)) + ROW + 8;
  const floor = height - DOTS - 24;
  const loose = visible(story.tabs).filter((tab) => !tab.tile && !tab.blank);
  const shut = folders.find((row) => !row.open && row.tabs.length && row.name === TRIP) ?? folders.find((row) => !row.open && row.tabs.length);
  if (story.page === "none" || !story.tabs.length) return gone();
  if (story.page === "new") {
    if (memory.typed) return;
    const [wide] = sizeOf("type");
    const box = Math.min(room * 0.42, 330);
    const x = left + room / 2;
    const y = height * 0.5;
    return {
      note: "type", at: [x - wide / 2 - (narrow ? 0 : 40), y + 92], tilt: -4, halo: true,
      arrow: { from: [x + wide / 2 - (narrow ? 14 : 30), y + 108], via: [x + box * 0.62, y + 84], to: [x + box * 0.4, y + 34], loop: narrow ? 0 : 13 },
      act: { label: "Type kyoto", run: () => hands()?.type("kyoto") },
    };
  }
  if (closed && !story.splits.some(({ tabs }) => tabs.some((id) => story.tabs.find((tab) => tab.id === id)?.active))) {
    const [wide] = sizeOf("real");
    return {
      note: "real", at: [left + (room - wide) / 2, height * 0.66], tilt: -4,
      act: { label: "Get Ardia", run: () => location.assign(`${base}/downloads/`) },
    };
  }

  if (story.profile !== 0) return play();

  if (!memory.saved && !story.tabs.some((tab) => !tab.tile && !tab.folder)) return gone();

  const target = !memory.opened && (loose.find(({ key }) => key === "guide") ?? loose.find(({ key }) => key === "map") ?? loose.find(({ active }) => !active));
  if (target) return open(target);
  if (!memory.opened && shut) return open(shut);

  if (splitUp) {
    const free = loose.filter(({ active, split }) => !active && !split);
    const pick = free.find(({ key }) => key === "map") ?? free.find(({ key }) => key === "guide") ?? free[0];
    if (pick) return drag(pick);
    if (shut) return open(shut);
  }

  const pair = visible(story.splits)[0];
  if (!memory.saved && pair && folder) {
    const [, tall] = sizeOf("keep");
    const y = bound(mix(middle(pair), middle(folder), 0.5) - tall * 0.5, 70, height - tall - 40);
    const reach = left + (narrow ? 60 : 104);
    return {
      note: "keep", at: [reach + 8, y], tilt: -4, ring: { ...ringed(pair), at: [left / 2, middle(pair)], size: [left * 0.49, 23] }, halo: true,
      arrow: { from: [left + 6, middle(pair)], via: [reach + (narrow ? 14 : 30), mix(middle(pair), middle(folder), 0.55)], to: [left + 7, middle(folder)] },
      beckon: [0, middle(folder) < middle(pair) ? -6 : 6],
      act: { label: "Save the split in this folder", run: () => hands()?.drag(rowOf(pair), () => [110, middle({ top: told?.story?.folders.find(({ id }) => id === folder.id)?.top ?? folder.top })], 700, true) },
    };
  }

  if (!memory.worked && story.profiles.length > 1) return memory.waited ? dot() : swipe();
  return play();

  function open(row: { top: number }): Placement {
    const [, tall] = sizeOf("open");
    const x = left + (narrow ? 58 : 100);
    const y = bound(Math.max(height * 0.555, middle(row) + 60), 80, height - tall - 40);
    return {
      note: "open", at: [x, y], tilt: -5, ring: ringed(row), halo: true,
      arrow: { from: [x - 14, y + tall * 0.5], via: [left + (narrow ? 34 : 50), y + tall * 0.45], to: [left + 6, middle(row) + 6], loop: narrow ? 10 : 15 },
      beckon: [-5, -4],
      act: { label: "Open this", run: () => hands()?.click(rowOf(row)) },
    };
  }

  function drag(pick: { top: number }): Placement {
    const [wide, tall] = sizeOf("drag");
    const act = { label: "Drag this tab next to the open one", run: () => hands()?.drag(rowOf(pick), () => narrow ? [left + room * 0.55, height - 60] : [width - 100, height * 0.46], 900) };
    if (narrow) {
      const y = bound(middle(pick) + 30, 90, height - tall - 200);
      return {
        note: "drag", at: [left + (room - wide) / 2 + 10, y], tilt: -4, ring: ringed(pick), halo: true, act,
        arrow: { from: [left + room * 0.42, y + tall + 12], via: [left + room * 0.3, height - 150], to: [left + room * 0.55, height - 54], loop: 15 },
        beckon: [2, 8],
      };
    }
    const y = height * 0.52;
    return {
      note: "drag", at: [width - wide - 86, y], tilt: -4, ring: ringed(pick), halo: true, act,
      arrow: { from: [left + 8, middle(pick) - 4], via: [mix(left, width, 0.5), Math.max(70, middle(pick) - 210)], to: [width - 74, y - 34], loop: 30 },
      beckon: [8, 4],
    };
  }

  function gone(): Placement {
    const [wide, tall] = sizeOf("gone");
    const alone = story!.page === "none";
    return {
      note: "gone", tilt: -4, at: alone ? [left + (room - wide) / 2, (height - tall) / 2] : lower("gone", 0).at,
      act: { label: "Start the demo over", run: startOver },
    };
  }

  function lower(note: Note, extra: number) {
    const [wide, tall] = sizeOf(note);
    const fits = floor - listEnd >= tall + extra;
    return {
      fits, wide, tall,
      at: (fits ? [(left - wide) / 2, mix(listEnd, floor - tall - extra, 0.62)] : [left + 40, height - tall - extra - 40]) as Point,
    };
  }

  function swipe(): Placement {
    const { fits, at: [x, y], tall } = lower("swipe", 44);
    const line = y + tall + 20;
    const start = fits ? left - 34 : x + 170;
    const end = fits ? 34 : x;
    return {
      note: "swipe", at: [x, y], tilt: -4, halo: !fits,
      arrow: { from: [start, line - 4], via: [mix(start, end, 0.5), line + 18], to: [end, line], loop: 13 },
      beckon: [-10, 0],
      act: { label: "Swipe to the Work profile", run: () => hands()?.swipe(300, 420) },
    };
  }

  function dot(): Placement {
    const x = left / 2 + (1 - (story!.profiles.length - 1) / 2) * DOT_GAP;
    const y = height - DOTS;
    const { fits, at, wide, tall } = lower("dot", 56);
    const from: Point = fits ? [at[0] + wide * 0.62, at[1] + tall + 4] : [at[0] - 8, at[1] + tall * 0.7];
    return {
      note: "dot", at, tilt: -4, halo: !fits, ring: { at: [x, y], size: [14, 13] },
      arrow: { from, via: fits ? [from[0] + 34, from[1] + 24] : [left - 20, at[1] + tall * 0.8], to: [x + 13, y - 17] },
      beckon: [-3, 5],
      act: { label: "Open the Work profile", run: () => hands()?.click([x, y]) },
    };
  }

  function play(): Placement | undefined {
    const [, natural] = sizeOf("play");
    const scale = Math.min(TEXT, (TEXT * (floor - listEnd - 6)) / natural);
    if (scale < 0.36) return;
    const [wide, tall] = sizeOf("play", scale);
    return { note: "play", scale, at: [(left - wide) / 2, mix(listEnd, floor - tall, 0.72)], tilt: -4 };
  }
}

function circle({ at: [x, y], size: [wide, tall] }: NonNullable<Placement["ring"]>) {
  const points: Point[] = [];
  const small = wide < 40;
  const around = Math.PI * (small ? 2.35 : 2.16);
  for (let turn = 0; turn <= 64; turn++) {
    const t = turn / 64;
    const angle = -2.5 - t * around;
    const drift = 1 + mix(-0.05, 0.07, t) * (small ? 1.6 : 1) + Math.sin(angle * 2 + x) * 0.02;
    const corner = small ? 1 : 0.7;
    const curve = (value: number) => Math.sign(value) * Math.abs(value) ** corner;
    points.push([x + wide * drift * curve(Math.cos(angle)), y + tall * drift * (small ? 1 : 1.02) * curve(Math.sin(angle)) - (small ? 0 : (Math.cos(angle) * 1.6))]);
  }
  return points;
}

function sweep({ from, via, to, loop = 0 }: NonNullable<Placement["arrow"]>) {
  const points: Point[] = [];
  const bend = (t: number): Point => [0, 1].map((axis) => (1 - t) ** 2 * from[axis]! + 2 * t * (1 - t) * via[axis]! + t * t * to[axis]!) as unknown as Point;
  const slope = (t: number): Point => {
    const [x, y] = [0, 1].map((axis) => 2 * (1 - t) * (via[axis]! - from[axis]!) + 2 * t * (to[axis]! - via[axis]!)) as [number, number];
    const size = Math.hypot(x, y) || 1;
    return [x / size, y / size];
  };
  const reach = Math.hypot(to[0] - from[0], to[1] - from[1]) + 1;
  const span = Math.min((loop * 3.3) / reach, 0.5);
  const begins = 0.46 - span / 2;
  const strides = [0, begins, begins + span, 1].slice(loop ? 0 : 3);
  const stops = strides.flatMap((end, part) => Array.from({ length: 36 }, (_, step) => mix(strides[part - 1] ?? 0, end, (step + 1) / 36)));
  for (const t of loop ? stops.slice(35) : [0, ...stops]) {
    const [x, y] = bend(t);
    const turn = loop ? bound((t - begins) / span, 0, 1) * Math.PI * 2 : 0;
    const [alongX, alongY] = slope(t);
    const side = to[0] < from[0] ? 1 : -1;
    const along = Math.sin(turn) * loop;
    const away = (1 - Math.cos(turn)) * loop * side;
    points.push([x + alongX * along - alongY * away, y + alongY * along + alongX * away]);
  }
  return points;
}

function barbs(line: Point[]) {
  const tip = line.at(-1)!;
  const before = line.at(-6)!;
  const angle = Math.atan2(tip[1] - before[1], tip[0] - before[0]);
  const arm = (turn: number, size: number): Point => [tip[0] - Math.cos(angle + turn) * size, tip[1] - Math.sin(angle + turn) * size];
  return [arm(0.62, 15), tip, arm(-0.5, 17)];
}

const pen = (points: Point[]) => `M${points.map(([x, y]) => `${x.toFixed(1)} ${y.toFixed(1)}`).join("L")}`;
const lengthOf = (points: Point[]) => points.reduce((total, [x, y], index) => (index ? total + Math.hypot(x - points[index - 1]![0], y - points[index - 1]![1]) : 0), 0);

function mark(name: "ring" | "arrow" | "head", points: Point[] | undefined, at: number) {
  const group = ink!.querySelector<SVGGElement>(`[data-${name}]`)!;
  if (!points) return at;
  const time = name === "head" ? 170 : Math.round(bound(lengthOf(points) * 1.15, 320, 760));
  for (const path of group.querySelectorAll("path")) path.setAttribute("d", pen(points));
  group.style.setProperty("--at", `${at}ms`);
  group.style.setProperty("--time", `${time}ms`);
  void group.getBoundingClientRect();
  group.toggleAttribute("data-on", true);
  return at + time + 40;
}

function clear() {
  for (const group of layer!.querySelectorAll("[data-on]")) group.removeAttribute("data-on");
  ink!.removeAttribute("data-beckon");
  button!.hidden = true;
  shown = "";
  current = undefined;
}

const lifted = () => document.documentElement.hasAttribute("data-takeover");

function seat() {
  const home = lifted() ? stage! : demo!;
  if (layer!.parentElement !== home) home.append(layer!);
  if (home === demo) return layer!.removeAttribute("style");
  const outer = home.getBoundingClientRect();
  const inner = demo!.getBoundingClientRect();
  layer!.style.inset = "auto";
  layer!.style.left = `${inner.left - outer.left}px`;
  layer!.style.top = `${inner.top - outer.top}px`;
  layer!.style.width = `${inner.width}px`;
  layer!.style.height = `${inner.height}px`;
}

function draw(placement: Placement, [width, height]: [number, number]) {
  seat();
  paper!.setAttribute("viewBox", `0 0 ${width} ${height}`);
  layer!.toggleAttribute("data-halo", Boolean(placement.halo));
  current = placement;
  let clock = 0;
  const { note, at, scale = TEXT, tilt = 0 } = placement;
  const group = note && words.get(note);
  if (note && group && at) {
    const [wide, tall] = sizeOf(note, scale);
    const lead = placement.ring ? 260 : 0;
    group.setAttribute("transform", `translate(${at[0]} ${at[1]}) rotate(${tilt} ${wide / 2} ${tall / 2}) scale(${scale})`);
    group.style.setProperty("--start", `${lead}ms`);
    void group.getBoundingClientRect();
    group.toggleAttribute("data-on", true);
    clock = lead + Number(group.dataset.written) * 0.72;
    if (placement.act) {
      const edge = 10;
      button!.setAttribute("aria-label", placement.act.label);
      Object.assign(button!.style, {
        left: `${((at[0] - edge) / width) * 100}%`,
        top: `${((at[1] - edge) / height) * 100}%`,
        width: `${((wide + 2 * edge) / width) * 100}%`,
        height: `${((tall + 2 * edge) / height) * 100}%`,
      });
      button!.hidden = false;
    }
  }
  const line = placement.arrow && sweep(placement.arrow);
  if (placement.ring) mark("ring", circle(placement.ring), 0);
  const drawn = mark("arrow", line, clock);
  const done = mark("head", line && barbs(line), drawn - 60);
  if (placement.beckon && !performing) {
    ink!.style.setProperty("--beckon-at", `${Math.round(done + 500)}ms`);
    ink!.style.setProperty("--beckon-x", `${placement.beckon[0]}px`);
    ink!.style.setProperty("--beckon-y", `${placement.beckon[1]}px`);
    ink!.toggleAttribute("data-beckon", true);
  }
}

function wait(placement: Placement | undefined) {
  if (placement?.note === "swipe" ? patience : !patience) return;
  clearTimeout(patience);
  patience = 0;
  if (placement?.note !== "swipe") return;
  patience = window.setTimeout(() => {
    patience = 0;
    memory.waited = true;
    show();
  }, PATIENCE);
}

function show() {
  if (!demo || !layer || !told?.story) return;
  layer.toggleAttribute("data-ready", true);
  const resting = !(demo.hasAttribute("data-live") || demo.hasAttribute("data-still")) || (lifted() && !stage?.hasAttribute("data-interactive"));
  if (reading !== openPage(told.story)) reading = undefined;
  const suggested = performing || resting ? undefined : place(told);
  const placement = reading && suggested?.halo ? undefined : suggested;
  const { act, ...drawing } = placement ?? {};
  const sketch = placement ? JSON.stringify([drawing, told.size]) : "";
  wait(placement);
  if (sketch && sketch === shown) {
    if (act) current!.act = act;
    clearTimeout(settling);
    wanted = sketch;
    return;
  }
  if (sketch === wanted && !shown) return;
  if (shown) clear();
  clearTimeout(settling);
  wanted = sketch;
  if (!placement) return;
  const { size } = told;
  settling = window.setTimeout(() => {
    draw(placement, size);
    shown = sketch;
  }, told.story.drag ? 120 : SETTLE);
}

function hands() {
  const view = frame?.contentWindow as (Window & typeof globalThis) | null | undefined;
  const surface = view?.document.querySelector("canvas");
  if (!view || !surface) return;
  const still = matchMedia("(prefers-reduced-motion: reduce)").matches;
  const paint = () => new Promise<void>((resolve) => view.requestAnimationFrame(() => resolve()));
  const rest = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));
  const point = (type: string, [clientX, clientY]: Point, buttons = 0, altKey = false) =>
    surface.dispatchEvent(new view.PointerEvent(type, {
      clientX, clientY, buttons, altKey, button: type === "pointermove" ? -1 : 0, view,
      bubbles: true, cancelable: true, composed: true, pointerId: 1, pointerType: "mouse", isPrimary: true,
    }));
  const press = async (at: Point, together = false) => {
    point("pointermove", at);
    await paint();
    point("pointerdown", at, 1, together);
    await paint();
  };
  return {
    rest,
    async hover(at: Point) {
      point("pointermove", at);
      await paint();
    },
    async click(at: Point) {
      await press(at);
      point("pointerup", at);
    },
    async type(text: string) {
      for (const letter of text) {
        view.document.execCommand("insertText", false, letter);
        await rest(still ? 0 : 90);
      }
    },
    async drag(from: Point, goal: () => Point, duration: number, together = false) {
      await press(from, together);
      const start = performance.now();
      for (let t = 0; t < 1; ) {
        t = still ? 1 : Math.min(1, (performance.now() - start) / duration);
        const eased = t < 0.5 ? 4 * t ** 3 : 1 - (-2 * t + 2) ** 3 / 2;
        const lift = together ? 0 : Math.sin(Math.PI * t) * -24;
        const to = goal();
        point("pointermove", [mix(from[0], to[0], eased), mix(from[1], to[1], eased) + lift], 1);
        await paint();
      }
      for (let step = 0; step < 4; step++) {
        await rest(still ? 40 : 80);
        point("pointermove", goal(), 1);
      }
      point("pointerup", goal());
    },
    async swipe(distance: number, duration: number) {
      const start = performance.now();
      let sent = 0;
      let began = false;
      const roll = (deltaX: number, phase: number) => {
        const event = new view.WheelEvent("wheel", { ...SWIPE_AT, deltaX, bubbles: true, cancelable: true, composed: true });
        Object.assign(event, { ardiaPhase: phase });
        surface.dispatchEvent(event);
      };
      for (let t = 0; t < 1; ) {
        t = still ? 1 : Math.min(1, (performance.now() - start) / duration);
        const at = distance * (t * t * (3 - 2 * t));
        roll(at - sent, began ? 2 : 1);
        began = true;
        sent = at;
        await paint();
      }
      roll(0, 3);
    },
  };
}

async function showSidebar() {
  const hand = hands();
  if (!hand) return;
  await hand.hover([60, 300]);
  await hand.hover([2, 300]);
  await hand.rest(420);
  await hand.click([102, 24]);
}

function startOver() {
  memory = fresh();
  (frame?.contentWindow as (Window & { ardiaRestartStory?: () => void }) | null)?.ardiaRestartStory?.();
}

function hear(news: Told) {
  told = news;
  if (!told.story) return;
  learn(told.story);
  show();
}

demo?.addEventListener("ardia-demo:page", (event) => {
  const news = (event as CustomEvent<Told>).detail;
  if (demo.hasAttribute("data-still") && !news.still) held = news;
  else {
    if (!news.still) held = undefined;
    hear(news);
  }
});

function wake() {
  if (!demo || demo.hasAttribute("data-live")) return Promise.resolve(true);
  return new Promise<boolean>((resolve) => {
    const settle = (live: boolean) => {
      started.disconnect();
      for (const type of ["pointerdown", "focusin"]) document.removeEventListener(type, leave);
      document.removeEventListener("scroll", pass);
      resolve(live);
    };
    const leave = ({ target }: Event) => {
      if (!demo.contains(target as Node)) settle(false);
    };
    const pass = () => {
      if (demo.getBoundingClientRect().bottom <= 0) settle(false);
    };
    const started = new MutationObserver(() => {
      const live = demo.hasAttribute("data-live");
      if (live || !demo.hasAttribute("data-still")) settle(live);
    });
    started.observe(demo, { attributeFilter: ["data-live", "data-still"] });
    for (const type of ["pointerdown", "focusin"]) document.addEventListener(type, leave);
    document.addEventListener("scroll", pass, { passive: true });
    demo.dispatchEvent(new CustomEvent("ardia-demo:wake"));
  });
}

async function press({ clientX, clientY }: MouseEvent) {
  if (!demo?.hasAttribute("data-still")) demo?.dispatchEvent(new CustomEvent("ardia-demo:wake"));
  if (!demo?.hasAttribute("data-still") || !told) return;
  const { left, top, width, height } = demo.getBoundingClientRect();
  const waiting = early;
  early = [((clientX - left) * told.size[0]) / width, ((clientY - top) * told.size[1]) / height];
  if (waiting) return;
  const live = await wake();
  const at = early;
  early = undefined;
  if (!live) return;
  frame?.focus({ preventScroll: true });
  await hands()?.click(at);
}

const poster = demo?.querySelector<HTMLElement>("[data-demo-poster]");
poster?.addEventListener("pointerdown", (event) => {
  if (event.pointerType !== "touch" && event.button === 0) press(event);
});
poster?.addEventListener("click", (event) => {
  if ((event as PointerEvent).pointerType === "touch") press(event);
});

frame?.addEventListener("load", () => {
  memory = fresh();
  const typed = (event: Event) => {
    const { key = "", metaKey, ctrlKey } = event as KeyboardEvent;
    if (event.type === "keydown" && (key.length !== 1 || metaKey || ctrlKey)) return;
    if (told?.story?.page !== "new" || memory.typed) return;
    memory.typed = true;
    show();
  };
  const view = frame.contentWindow!;
  view.addEventListener("blur", () => setTimeout(() => {
    if (!told?.story || view.document.activeElement?.tagName !== "IFRAME") return;
    reading = openPage(told.story);
    show();
  }));
  view.addEventListener("focus", () => {
    reading = undefined;
    show();
  });
  for (const type of ["keydown", "input"]) view.addEventListener(type, typed, true);
});

if (demo && stage) {
  const ready = new MutationObserver(() => {
    if (held && demo.hasAttribute("data-live")) {
      hear(held);
      held = undefined;
    } else show();
  });
  ready.observe(stage, { attributeFilter: ["data-interactive"] });
  ready.observe(demo, { attributeFilter: ["data-live", "data-still"] });
  const follow = () => current && seat();
  new ResizeObserver(follow).observe(demo);
  const plate = demo.closest(".showcase-plate");
  if (plate) new MutationObserver(follow).observe(plate, { attributeFilter: ["style"] });
}

button?.addEventListener("click", async () => {
  if (performing || !current?.act) return;
  if (!(await wake())) return;
  const run = current?.act?.run;
  if (!run || performing) return;
  performing = true;
  show();
  frame?.focus({ preventScroll: true });
  await run();
  performing = false;
  show();
});
