import { whenSeen } from "../features/spring.ts";
import { reduced } from "./motion.ts";

const hopTime = 620;

const onceShown = (node: Element, run: () => void) => {
  const seen = new IntersectionObserver(
    ([entry]) => {
      if (entry.intersectionRatio < 0.9) return;
      seen.disconnect();
      run();
    },
    { threshold: 0.9 },
  );
  seen.observe(node);
};

export function launches(root: HTMLElement) {
  const displays = [...root.querySelectorAll<HTMLElement>("[data-display]")];
  const sticks = [...root.querySelectorAll<HTMLElement>("[data-stick]")];
  let timers: number[] = [];
  const bounces = new Map<HTMLElement, Animation>();

  const bounce = (display: HTMLElement) => {
    const icon = display.querySelector<HTMLElement>("[data-launching]")!;
    const hop = icon.animate(
      [
        { transform: "none", easing: "cubic-bezier(0.2, 0.6, 0.35, 1)" },
        { transform: "translateY(-85%)", easing: "cubic-bezier(0.65, 0, 0.8, 0.4)" },
        { transform: "none" },
      ],
      { duration: hopTime, iterations: Infinity },
    );
    bounces.set(display, hop);
  };
  const land = (display: HTMLElement) => {
    const hop = bounces.get(display);
    hop?.effect?.updateTiming({ iterations: Math.floor(Number(hop.currentTime) / hopTime) + 1 });
  };

  const reset = (shut: boolean) => {
    timers.forEach(clearTimeout);
    timers = [];
    for (const display of displays) {
      bounces.get(display)?.cancel();
      display.toggleAttribute("data-shut", shut);
    }
    bounces.clear();
  };
  const open = (after: number) => {
    timers = [
      window.setTimeout(() => displays.forEach(bounce), after),
      ...displays.map((display) =>
        window.setTimeout(() => {
          display.removeAttribute("data-shut");
          land(display);
        }, after + Number(display.dataset.opens)),
      ),
    ];
  };

  if (!reduced.matches) {
    reset(true);
    for (const stick of sticks) stick.setAttribute("data-empty", "");
    whenSeen(displays[0], () => {
      if (!reduced.matches && displays[0].hasAttribute("data-shut") && !timers.length) open(350);
    });
    for (const stick of sticks) onceShown(stick, () => stick.removeAttribute("data-empty"));
  }
  reduced.addEventListener("change", () => {
    if (!reduced.matches) return;
    reset(false);
    for (const stick of sticks) stick.removeAttribute("data-empty");
  });
  return {
    replay() {
      if (reduced.matches) return;
      reset(true);
      open(260);
    },
  };
}
