export {};

type Spring = { at: number; speed: number; goal: number };
type Piece = { x: number; y: number; springs: Spring[]; draw: (piece: Piece) => void };
type Card = { card: HTMLElement; bars: Piece[]; dots: Piece[]; rings: Piece[] };

const stiffness = 460;
const damping = 23;
const ringStiffness = 180;
const ringDamping = 24;
const longestFrame = 1 / 30;
const stepsPerFrame = 4;
const reduced = matchMedia("(prefers-reduced-motion: reduce)");

const spring = (at: number): Spring => ({ at, speed: 0, goal: at });
const near = (distance: number, reach: number) => Math.exp(-((distance / reach) ** 2));

function measure(card: HTMLElement): Card {
  const origin = card.getBoundingClientRect();
  const pieces = (selector: string, rests: number[], draw: (node: HTMLElement | SVGElement, piece: Piece) => void) =>
    [...card.querySelectorAll<HTMLElement | SVGElement>(selector)].map((node) => {
      const box = node.getBoundingClientRect();
      return {
        x: box.left + box.width / 2 - origin.left,
        y: box.top + box.height / 2 - origin.top,
        springs: rests.map(spring),
        draw: (piece: Piece) => draw(node, piece),
      };
    });
  return {
    card,
    bars: pieces(".pips i", [1], (node, { springs: [height] }) => (node.style.scale = `1 ${height.at.toFixed(3)}`)),
    dots: pieces(".dots i", [0, 0], (node, { springs: [x, y] }) => (node.style.translate = `${x.at.toFixed(2)}px ${y.at.toFixed(2)}px`)),
    rings: pieces(".ring", [0, 1], (node, { springs: [turn, size] }) => {
      node.style.rotate = `${(turn.at - 90).toFixed(2)}deg`;
      node.style.scale = size.at.toFixed(3);
    }),
  };
}

function handle(card: HTMLElement) {
  let parts: Card | undefined;
  let frame = 0;
  let last = 0;
  let pressed = false;
  let pointer: { x: number; y: number } | undefined;

  const clear = () => {
    if (!parts) return;
    for (const bar of card.querySelectorAll<HTMLElement>(".pips i")) bar.style.scale = "";
    for (const dot of card.querySelectorAll<HTMLElement>(".dots i")) dot.style.translate = "";
    for (const ring of card.querySelectorAll<SVGElement>(".ring")) {
      ring.style.rotate = "";
      ring.style.scale = "";
    }
    parts = undefined;
  };

  const aim = () => {
    if (!parts) return;
    for (const { x, y, springs } of parts.bars) {
      const pull = pointer ? near(pointer.x - x, 24) * near(Math.max(0, Math.abs(pointer.y - y) - 16), 9) : 0;
      springs[0].goal = 1 + pull * (pressed ? -0.45 : 0.42);
    }
    for (const { x, y, springs } of parts.dots) {
      const dx = pointer ? x - pointer.x : 0;
      const dy = pointer ? y - pointer.y : 0;
      const distance = Math.hypot(dx, dy) || 1;
      const push = pointer ? near(distance, 22) * (pressed ? 26 : 13) : 0;
      springs[0].goal = (dx / distance) * push;
      springs[1].goal = (dy / distance) * push;
    }
    for (const { x, y, springs } of parts.rings) {
      const pull = pointer ? near(Math.max(0, Math.hypot(pointer.x - x, pointer.y - y) - 18), 8) : 0;
      springs[0].goal = pointer ? pull * Math.max(-1, Math.min(1, (pointer.x - x) / 22)) * 10 : 0;
      springs[1].goal = 1 + pull * (pressed ? -0.04 : 0.04);
    }
  };

  const tick = (now: number) => {
    const step = Math.min(longestFrame, (now - last) / 1000) / stepsPerFrame;
    last = now;
    let moving = false;
    aim();
    for (const piece of [...parts!.bars, ...parts!.dots, ...parts!.rings]) {
      let active = false;
      const calm = parts!.rings.includes(piece);
      piece.springs.forEach((s) => {
        for (let n = 0; n < stepsPerFrame; n++) {
          s.speed += ((s.goal - s.at) * (calm ? ringStiffness : stiffness) - s.speed * (calm ? ringDamping : damping)) * step;
          s.at += s.speed * step;
        }
        if (Math.abs(s.goal - s.at) > 0.002 || Math.abs(s.speed) > 0.02) active = true;
        else {
          s.at = s.goal;
          s.speed = 0;
        }
      });
      piece.draw(piece);
      moving ||= active;
    }
    frame = moving ? requestAnimationFrame(tick) : 0;
  };
  const wake = () => {
    if (frame) return;
    last = performance.now();
    frame = requestAnimationFrame(tick);
  };

  const follow = (event: PointerEvent) => {
    if (reduced.matches || card.hasAttribute("data-waiting")) return;
    parts ??= measure(card);
    const origin = card.getBoundingClientRect();
    pointer = { x: event.clientX - origin.left, y: event.clientY - origin.top };
    wake();
  };
  const release = () => {
    pointer = undefined;
    pressed = false;
    if (parts) wake();
  };

  card.addEventListener("pointermove", follow);
  card.addEventListener("pointerdown", (event) => {
    if (reduced.matches) return;
    pressed = true;
    follow(event);
  });
  card.addEventListener("pointerup", (event) => {
    pressed = false;
    if (event.pointerType !== "mouse") release();
    else if (parts) wake();
  });
  card.addEventListener("pointerleave", release);
  card.addEventListener("pointercancel", release);
  reduced.addEventListener("change", () => {
    if (!reduced.matches) return;
    cancelAnimationFrame(frame);
    frame = 0;
    pointer = undefined;
    pressed = false;
    clear();
  });
  new ResizeObserver(() => {
    if (!frame) clear();
  }).observe(card);
}

for (const card of document.querySelectorAll<HTMLElement>("[data-matchup]")) handle(card);
