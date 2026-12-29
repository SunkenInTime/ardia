export {};

const bar = document.querySelector<HTMLElement>("[data-bar]");
const row = bar?.querySelector<HTMLElement>(".bar-inner");
const stage = document.querySelector<HTMLElement>(".scene-stage");
const hero = document.querySelector<HTMLElement>(".hero");
const browser = stage?.querySelector<HTMLElement>("[data-demo]");
const settleFrames = 12;

if (bar && row) {
  let still = 0;
  let frame = 0;
  let previousEdge = 0;

  const paint = () => {
    frame = 0;
    const { height } = bar.getBoundingClientRect();
    const scene = stage?.getBoundingClientRect();
    let next: string;
    let edge = 0;
    if (!scene?.height) {
      const clear = hero ? hero.getBoundingClientRect().bottom > height : scrollY < 4;
      next = clear ? "clear" : "page";
    } else if (scene.top < 0) {
      edge = scene.bottom;
      next = edge > 0 ? "leaving" : "page";
    } else {
      edge = browser?.getBoundingClientRect().top ?? 0;
      next = edge > 0 ? "stage" : "clear";
    }
    const crossing = edge > 0 && edge < height;
    if (crossing) {
      row.style.setProperty("--nav-stage", String(edge / height));
    } else if (row.hasAttribute("data-crossing")) {
      row.style.removeProperty("--nav-stage");
    }
    row.toggleAttribute("data-crossing", crossing);
    if (next !== bar.dataset.tone) bar.dataset.tone = next;
    still = edge === previousEdge ? still + 1 : 0;
    previousEdge = edge;
    if (scene?.height && scene.top >= 0 && still < settleFrames) frame = requestAnimationFrame(paint);
  };

  const wake = () => {
    still = 0;
    frame ||= requestAnimationFrame(paint);
  };
  addEventListener("scroll", wake, { passive: true });
  addEventListener("resize", wake);
  wake();
}
