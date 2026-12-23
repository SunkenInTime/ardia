import { calm, springs, whenSeen } from "./spring";

const swapEvery = 2300;
const rest = { lift: 0, spread: 0 };

export function engines(card: HTMLElement) {
  const lid = card.querySelector<SVGGElement>("[data-lid]")!;
  const layers = [...card.querySelectorAll<SVGGElement>("[data-layer]")];
  const stack = springs(rest, { response: 0.5, damping: 0.6 }, ({ lift, spread }) => {
    lid.setAttribute("transform", `translate(0 ${(-lift).toFixed(2)})`);
    for (const layer of layers) layer.setAttribute("transform", `translate(0 ${((1 - Number(layer.dataset.layer)) * spread).toFixed(2)})`);
  });
  const run = (engine: "chromium" | "webkit") => {
    if (card.dataset.engine === engine) return;
    card.dataset.engine = engine;
    stack.kick({ lift: 230 });
  };

  if (!calm() && card.getBoundingClientRect().bottom > 0) {
    card.setAttribute("data-waiting", "");
    whenSeen(card, () => card.removeAttribute("data-waiting"));
  }
  card.addEventListener("pointerenter", (event) => {
    if (event.pointerType === "mouse") stack.to({ lift: 10, spread: 7 });
  });
  card.addEventListener("pointerleave", () => stack.to(rest));

  let swap = 0;
  return (playing: boolean) => {
    clearInterval(swap);
    if (playing) swap = window.setInterval(() => run(card.dataset.engine === "webkit" ? "chromium" : "webkit"), swapEvery);
  };
}
