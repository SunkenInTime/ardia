import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { sleep } from "../../../../scripts/lib/instance.mjs";

export function pointer(input) {
  const events = [];
  async function send(type, x, y) {
    events.push({ x, y, at: Date.now() });
    await input({ type, x, y, native: true });
  }
  async function move(x, y, ms = 0, type = "move") {
    const from = events.at(-1);
    if (!from || !ms) return send(type, x, y);
    const start = performance.now();
    for (;;) {
      const t = Math.min(1, (performance.now() - start) / ms);
      const k = t * t * (3 - 2 * t);
      await send(type, Math.round(from.x + k * (x - from.x)), Math.round(from.y + k * (y - from.y)));
      if (t === 1) break;
      await sleep(13);
    }
  }
  async function click(x, y) {
    await move(x, y, 430);
    await send("down", x, y);
    await sleep(85);
    await send("up", x, y);
  }
  async function drag(x, y, ms, hold = 100) {
    const from = events.at(-1);
    await send("down", from.x, from.y);
    await sleep(90);
    await move(x, y, ms, "drag");
    await sleep(hold);
    await send("up", x, y);
  }
  return { events, move, click, drag };
}

export function overlay(root, { pt, hot }, { events, start, duration, cuts }, width) {
  const outputWidth = 1120;
  const scale = outputWidth / width;
  const commands = events.map(({ x, y, at }) => {
    const t = Math.max(0, at - start) / 1000;
    const px = Math.round((x - hot[0]) * scale);
    const py = Math.round((y - hot[1]) * scale);
    return `${t} overlay x ${px}, overlay y ${py};`;
  });
  const path = join(root, "pointer.txt");
  writeFileSync(path, commands.join("\n"));
  const escaped = path.replaceAll("'", "'\\\\\\''");
  const [w, h] = pt.map(n => Math.round(n * scale));
  const edit = timeline({ cuts, duration });
  const filter = `[0:v]fps=30,scale=${outputWidth}:-2:flags=lanczos,sendcmd=f='${escaped}'[film];[1:v]scale=${w}:${h}:flags=lanczos[arrow];[film][arrow]overlay=x=-100${edit}`;
  return ["-i", join(root, "cursor-arrow.png"), "-filter_complex", filter];
}

export function timeline({ cuts, duration }) {
  const omitted = cuts.map(([from, to]) => `between(t,${from},${to})`).join("+");
  return omitted ? `,trim=duration=${duration},select='not(${omitted})',setpts=N/(30*TB)` : "";
}
