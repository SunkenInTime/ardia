import { whileVisible } from "../features/spring.ts";

export const reduced = matchMedia("(prefers-reduced-motion: reduce)");

export function whileMoving(node: Element, change: (running: boolean) => void) {
  let visible = false;
  const update = () => change(visible && !reduced.matches);
  whileVisible(node, (shown) => {
    visible = shown;
    update();
  });
  reduced.addEventListener("change", update);
}
