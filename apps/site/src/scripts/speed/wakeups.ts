import { loadColor } from "../../data/loadColor.ts";
import { reduced, whileMoving } from "./motion.ts";

const glow = 1000;
const frameGap = 1000 / 32;

type Draw = (cell: number, on: number, color: string) => void;

export function wakeups(cells: number, draw: Draw) {
  const lit = new Map<number, { at: number; color: string }>();
  let rate = 0;
  let next = 0;
  let frame = 0;
  let last = 0;

  const tick = (now: number) => {
    frame = requestAnimationFrame(tick);
    if (now - last < frameGap) return;
    if (now - last > 500) next = now;
    last = now;
    while (rate > 0 && next <= now) {
      const dark = Array.from({ length: cells }, (_, cell) => cell).filter((cell) => !lit.has(cell));
      if (dark.length) lit.set(dark[Math.floor(Math.random() * dark.length)], { at: next, color: loadColor((lit.size + 1) / cells) });
      next += (1000 / rate) * (0.5 + Math.random());
    }
    for (const [cell, { at, color }] of lit) {
      const age = (now - at) / glow;
      if (age >= 1) lit.delete(cell);
      draw(cell, age >= 1 ? 0 : (1 - age) ** 0.8, color);
    }
  };

  return {
    run(perSecond: number) {
      rate = perSecond;
      if (frame) return;
      last = next = performance.now();
      frame = requestAnimationFrame(tick);
    },
    stop() {
      cancelAnimationFrame(frame);
      frame = 0;
    },
    clear() {
      for (const cell of lit.keys()) draw(cell, 0, "transparent");
      lit.clear();
      next = performance.now();
    },
  };
}

export function liveDies(root: ParentNode) {
  for (const die of root.querySelectorAll<HTMLElement>("[data-die]")) {
    const cells = [...die.querySelectorAll<HTMLElement>("i")];
    const initial = cells.map((cell) => cell.style.cssText);
    const life = wakeups(cells.length, (cell, on, color) => {
      cells[cell].style.setProperty("--on", on.toFixed(3));
      cells[cell].style.setProperty("--load", color);
    });
    let started = false;
    whileMoving(die, (running) => {
      if (!running) {
        life.stop();
        if (started && reduced.matches) {
          life.clear();
          cells.forEach((cell, index) => (cell.style.cssText = initial[index]));
          started = false;
        }
        return;
      }
      if (!started) for (const cell of cells) cell.style.setProperty("--on", "0");
      started = true;
      life.run(Number(die.dataset.rate));
    });
  }
}
