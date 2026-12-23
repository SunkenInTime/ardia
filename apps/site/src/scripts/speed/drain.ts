import { loadColor } from "../../data/loadColor";
import { calm, whileVisible } from "../features/spring";

const pace = 13;
const densest = 49;

function drain(node: HTMLElement) {
  const canvas = node.querySelector("canvas")!;
  const pen = canvas.getContext("2d")!;
  const rate = Number(node.dataset.rate);
  const color = loadColor(rate / densest);
  const gap = 1000 / rate;
  let travel = pace * (canvas.clientWidth || 120);
  let sparks = Array.from({ length: Math.ceil(travel / gap) }, (_, n) => ({ age: n * gap, drift: Math.random() - 0.5 }));
  let next = gap;
  let frame = 0;
  let last = 0;

  const draw = () => {
    const { clientWidth: wide, clientHeight: tall } = canvas;
    if (!wide) return;
    travel = pace * wide;
    const scale = Math.min(3, devicePixelRatio);
    if (canvas.width !== Math.round(wide * scale) || canvas.height !== Math.round(tall * scale)) {
      canvas.width = Math.round(wide * scale);
      canvas.height = Math.round(tall * scale);
    }
    const tube = tall * 0.2;
    const middle = tall / 2;
    const sway = tall * 0.1;
    const height = (t: number) => middle + Math.sin(t * 2 * Math.PI) * sway * Math.sin(t * Math.PI);
    pen.setTransform(scale, 0, 0, scale, 0, 0);
    pen.clearRect(0, 0, wide, tall);
    pen.beginPath();
    for (let n = 0; n <= 48; n++) pen.lineTo((n / 48) * wide, height(n / 48));
    pen.lineWidth = tube;
    pen.strokeStyle = "#0f182c";
    pen.stroke();
    pen.fillStyle = color;
    for (const { age, drift } of sparks) {
      const t = age / travel;
      const size = tube * 0.13;
      const x = t * wide;
      const y = height(t) + drift * (tube - size * 3.4);
      pen.globalAlpha = 0.2;
      pen.beginPath();
      pen.arc(x, y, size * 2, 0, 7);
      pen.fill();
      pen.globalAlpha = 1;
      pen.beginPath();
      pen.arc(x, y, size, 0, 7);
      pen.fill();
    }
  };

  const tick = (now: number) => {
    frame = requestAnimationFrame(tick);
    const passed = Math.min(100, now - last);
    last = now;
    for (const one of sparks) one.age += passed;
    sparks = sparks.filter(({ age }) => age < travel);
    next -= passed;
    while (next <= 0) {
      sparks.push({ age: -next, drift: Math.random() - 0.5 });
      next += gap;
    }
    draw();
  };

  draw();
  new ResizeObserver(draw).observe(canvas);
  if (calm()) return;
  whileVisible(node, (visible) => {
    cancelAnimationFrame(frame);
    if (!visible) return;
    last = performance.now();
    frame = requestAnimationFrame(tick);
  });
}

export const drains = (root: ParentNode) => root.querySelectorAll<HTMLElement>("[data-drain]").forEach(drain);
